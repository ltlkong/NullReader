//! The standard light engine: fetch over HTTP and stream judged documents straight through.

mod identity;
mod page;
mod render;

use std::sync::Arc;
use std::time::Duration;

use crate::content::{self, Content, Kind};
use crate::judge::{DocumentKind, Held, Judged, Reply, Runs, outcome};
use async_trait::async_trait;
use futures::StreamExt;
use http::HeaderMap;
use nr_shared::held::weigh::Weigh;
use nr_shared::machine::Capacity;
use nr_shared::model::{
    Delivers, EngineClass, Failure, FailureReason, Feature, Route, Verb, WarmKey,
};
use nr_shared::producer::Declaration;
use nr_shared::registry::Changes;
use nr_shared::site::request_address;
use tokio::time::Instant;
use url::Url;

use self::identity::Opened;
pub use self::page::LightPage;
pub use self::render::{LightRenderer, RenderPage, RenderRequest, Renderer};
use super::drive::{Drive, Failing, Look, Part, Watched};
use super::page::join;
use super::requests::{PagePolicy, context_id};
use super::sheets::{self, AsLoaded, Fetching, Sheet};
use super::{Equipment, FetchedPage, Release, ScrapeEngine, whole};
use crate::engine::live::{DocumentFailure, DocumentResponse, PageEvent, PageEvents};
use crate::interfaces::bundle::{BrowserIdentity, Cookie};
use crate::interfaces::tool::{
    BodyStream, Connections, HttpClient, HttpRequest, HttpResponse, HttpSession, ToolError,
};
use crate::interfaces::{EngineNotes, FetchContext, ScrapeError};
pub use crate::net::relay::RelayConfig;
use crate::net::relay::{Document, OpenRelay, Relay, response_headers};
use crate::runtime::config::LightConfig;
use crate::warm::Kept;

/// What the light engine does at once and holds.
#[derive(Debug, Clone)]
pub struct LightSizes {
    /// Steps at once.
    pub steps: Capacity,
    /// What the visitors' connections it keeps between steps (warm states' and sessions') may
    /// weigh, in bytes.
    pub connections: u64,
}

/// A visitor's connections, kept between its steps: what they hold is what they weigh.
struct Visitor(Arc<dyn Connections>);

impl Weigh for Visitor {
    fn heap(&self) -> usize {
        usize::try_from(self.0.bytes()).unwrap_or(usize::MAX)
    }
}

/// What a page in a renderer that lays nothing out is given in its main world before its own
/// scripts, the renderer's faults corrected.
const CORRECTIONS: &str = include_str!("corrections.js");

/// The verbs a renderer's pages run, decided here alone: those its tool runs (`acts`) but `reload`
/// and `visit`, which a renderer never runs (the verbs table of `actions.md`): another
/// document on a renderer is fetched by the client, not by the page.
fn verbs(acts: &[Verb]) -> Vec<Verb> {
    acts.iter()
        .copied()
        .filter(|v| !matches!(v, Verb::Reload | Verb::Visit))
        .collect()
}

/// Plain HTTP: proxy, session cookies and warm pages always; with a renderer, class light,
/// rendering and the verbs its pages run ([`verbs`]); without one, class http.
fn declaration(renders: Option<&[Verb]>) -> Declaration {
    let mut features = vec![Feature::Proxy, Feature::Session, Feature::WarmPages];
    let class = if renders.is_some() {
        features.push(Feature::Render);
        EngineClass::Light
    } else {
        EngineClass::Http
    };
    let acts = renders.unwrap_or_default();
    Declaration::scraper(
        class,
        features,
        content::kinds(class),
        vec![content::CONTENT],
    )
    .acting(acts)
}

/// The standard light engine (see the module): an HTTP client, and a renderer when the scraper has
/// one.
pub struct LightEngine {
    http: Box<dyn HttpClient>,
    rendering: Option<Rendering>,
    /// Steps at once ([`ScrapeEngine::concurrency`]).
    steps: Capacity,
    /// The connections of each visitor whose step went well, kept for its next step: a warm
    /// route's on its origin through its exit, or a step of the same session.
    kept: Arc<Kept<Visitor>>,
}

impl std::fmt::Debug for LightEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightEngine")
            .field("steps", &self.steps)
            .field("kept", &self.kept)
            .finish_non_exhaustive()
    }
}

/// The renderer, the verbs its pages run ([`verbs`]) and the relay its pages go
/// through.
struct Rendering {
    renderer: Box<dyn Renderer>,
    acts: Vec<Verb>,
    relay: Relay,
}

/// A step's document to render ([`LightEngine::render`]).
struct LightRender<'a> {
    ctx: &'a FetchContext,
    equipment: &'a Equipment,
    /// When the step began.
    started: Instant,
    /// The step's HTTP session and who it presents itself as.
    opened: Opened,
    /// The document's reply, its body read on from what was held.
    resp: HttpResponse,
    /// What the judge held of the document.
    held: Held,
    /// Why it is rendered.
    why: &'a str,
}

/// What a renderer's page is drawn from ([`draw`]), the relay open for it.
struct Draw<'a> {
    rendering: &'a Rendering,
    relay: &'a mut OpenRelay,
    /// The address the document was fetched at, where the page goes.
    url: &'a str,
    /// The cookies of the step's session, as the page starts with them.
    cookies: &'a [Cookie],
    /// Who the step presents itself as, as the page is told.
    identity: &'a BrowserIdentity,
    /// How long the document took to come, from the start of its fetch.
    fetched_in: Duration,
}

/// The page as fetched.
fn page(resp: HttpResponse, content: Content) -> FetchedPage {
    FetchedPage::streaming(
        resp.status,
        resp.headers,
        resp.final_url,
        content,
        resp.body,
        resp.headers_at,
    )
}

/// The body of a reply taken as it was sent, which nothing parses: its document is whole and parsed
/// at the body's end (`EngineNotes::document_parsed`), told `notes` as it is read to its end, or at
/// once when the part held while it was judged `ended` it.
fn taken_as_sent(body: BodyStream, ended: bool, notes: &EngineNotes) -> BodyStream {
    if ended {
        notes.document_parsed();
        return body;
    }
    let notes = notes.clone();
    let told = futures::stream::once(async move { notes.document_parsed() })
        .filter_map(|()| std::future::ready(None::<Result<bytes::Bytes, ScrapeError>>));
    body.chain(told).boxed()
}

fn render_failed(message: impl Into<String>) -> ScrapeError {
    Failure::new(FailureReason::RenderFailed, message).into()
}

impl LightEngine {
    /// Assembles a light scraper with `sizes` (`RuntimeConfig::sizes`).
    ///
    /// # Errors
    /// [`ToolError`] when the HTTP client cannot reproduce the built-in identity, or a renderer is
    /// given without `light.relay`, or the relay's host does not resolve or its CA certificate or
    /// key cannot be read or used.
    pub fn new(
        http: impl HttpClient,
        renderer: Option<Box<dyn Renderer>>,
        cfg: LightConfig,
        sizes: LightSizes,
    ) -> Result<Self, ToolError> {
        identity::check(&http)?;
        let rendering = match renderer {
            Some(renderer) => {
                let relay = cfg.relay.as_ref().ok_or_else(|| {
                    ToolError::new(
                        "a renderer needs light.relay (host, ca_cert, ca_key): \
                         every request of a rendered page goes through the relay",
                    )
                })?;
                let relay = Relay::load(relay, renderer.address())?;
                Some(Rendering {
                    acts: verbs(renderer.acts()),
                    renderer,
                    relay,
                })
            }
            None => None,
        };
        Ok(Self {
            http: Box::new(http),
            rendering,
            steps: sizes.steps,
            kept: Arc::new(Kept::new(sizes.connections)),
        })
    }

    /// The step's connections (2026-12-07): a warm route's are those kept to its origin
    /// through its exit, and its record says so; a session's step takes those its session's last
    /// step kept, if any; any other is a new visitor, with connections of its own.
    fn connections(&self, ctx: &FetchContext) -> Result<Arc<dyn Connections>, ScrapeError> {
        if matches!(ctx.job.route, Route::Warm { .. }) {
            let Some(Visitor(connections)) =
                self.kept.take_warm(&ctx.job.site.origin, ctx.proxy())
            else {
                return Err(Failure::new(
                    FailureReason::NoParkedPage,
                    format!(
                        "no connection to {} is kept through its exit",
                        ctx.job.site.origin
                    ),
                )
                .into());
            };
            ctx.notes.warm();
            return Ok(connections);
        }
        if let Some(session) = ctx.job.route.session()
            && let Some(Visitor(connections)) = self.kept.take_session(&session.storage_key)
        {
            return Ok(connections);
        }
        self.http.connections()
    }

    /// Keep the step's connections once the runtime reports success: a session's for its next step,
    /// any other as the warm state of its origin through its exit while one of them is open. A step
    /// that failed keeps none.
    fn keep_on_success(
        &self,
        ctx: &FetchContext,
        connections: Arc<dyn Connections>,
        page: &mut FetchedPage,
    ) {
        let kept = self.kept.clone();
        let session = ctx.job.route.session().map(|s| s.storage_key.clone());
        let key = ctx.warm_key();
        page.release = Some(Release::new(move |ok| {
            if !ok {
                return;
            }
            if let Some(storage_key) = session {
                kept.keep_session(storage_key, Visitor(connections));
            } else {
                let closed = connections.closed();
                kept.keep_warm(key, Visitor(connections), closed);
            }
        }));
    }

    /// Render the step's document in the renderer, behind a relay of its own ([`draw`]).
    async fn render(&self, render: LightRender<'_>) -> Result<FetchedPage, ScrapeError> {
        let LightRender {
            ctx,
            equipment,
            started,
            opened,
            resp,
            held,
            why,
        } = render;
        let Some(rendering) = &self.rendering else {
            return Err(render_failed(format!("{why}; no renderer configured")));
        };
        let HttpResponse {
            status,
            headers,
            final_url,
            headers_at,
            body: rest,
        } = resp;
        // The page starts from the document already downloading: the rest of it is read, never
        // fetched again.
        let body = whole(held, rest).await?;
        // How long the document took to come.
        let fetched_in = started.elapsed();
        let url = request_address(
            Url::parse(&final_url).map_err(|e| ScrapeError::engine("document url", e))?,
        );
        let document = Document {
            url,
            status: http::StatusCode::from_u16(status)
                .map_err(|e| ScrapeError::engine("document status", e))?,
            headers: response_headers(&headers),
            body,
        };
        let reply = DocumentResponse {
            status,
            headers,
            url: final_url,
        };
        let policy = Arc::new(PagePolicy::relay(
            &equipment.judge,
            ctx.url(),
            equipment.store.clone(),
        ));
        let mut relay = rendering
            .relay
            .open(
                opened.session.clone(),
                context_id(&ctx.clock),
                ctx.proxy_url(),
                document,
                reply.clone(),
                policy.clone(),
                ctx.traffic.clone(),
            )
            .await
            .map_err(|e| ScrapeError::engine("relay listener", e))?;
        let rendered_at = Instant::now();
        let cookies = opened.session.state()?.cookies;
        let drive = Drive {
            ctx,
            judge: &equipment.judge,
            acting: &equipment.acting,
            can: &rendering.acts,
            scoped: rendering.renderer.scopes_styles(),
            policy: &policy,
            started,
        };
        let drawn = draw(
            &drive,
            Draw {
                rendering,
                relay: &mut relay,
                url: &reply.url,
                cookies: &cookies,
                identity: &opened.identity,
                fetched_in,
            },
        )
        .await;
        // Nothing of the page goes out once the render is over.
        drop(relay);
        ctx.notes.rendered(rendered_at.elapsed());
        // A page that went to another document while it was read is one the renderer could not
        // finish.
        let look = drawn.map_err(|err| match err {
            ScrapeError::Moved(why) => render_failed(format!(
                "the page went to another document while it was read ({why})"
            )),
            err => err,
        })?;
        tracing::debug!(url = %ctx.url(), why, "rendered");

        // A render still loading when its time ran out failed as a page that did not become whole
        // in time (`drive`).
        if look.judged.held.is_blank() {
            return Err(render_failed("document still empty after rendering"));
        }
        // The style sheets the page links to, for the parses that read how it looks: those the
        // relay brought the renderer, nothing fetched (owner, 2026-12-08: no second load of what
        // the renderer loaded).
        let sheets = if ctx.job.sheets && outcome::delivered(look.status, look.judgement()) {
            let html = join(look.judged.held.chunks.clone());
            let source = AsLoaded {
                loaded: policy.loaded_sheets(),
                page: None,
            };
            sheets::read(ctx, html, Some("utf-8"), &look.final_url, &source).await
        } else {
            Vec::new()
        };
        let mut page = FetchedPage::judged(
            look.status,
            look.headers,
            look.final_url,
            look.judged,
            headers_at,
        );
        page.sheets = sheets;
        Ok(page)
    }

    async fn fetch_page(
        &self,
        ctx: &FetchContext,
        equipment: &Equipment,
        connections: &dyn Connections,
    ) -> Result<FetchedPage, ScrapeError> {
        let started = Instant::now();
        let opened = identity::open(ctx, self.http.as_ref(), connections)?;
        // A warm route's document goes out on the connection kept, or not at all: with that one
        // closed, its step is no warm step (`NetError::NotKept`).
        let navigation = HttpRequest {
            kept_only: matches!(ctx.job.route, Route::Warm { .. }),
            ..HttpRequest::navigation(ctx.url())
        };
        let mut resp = opened.session.send(navigation).await?;
        ctx.notes.document_came();
        let (content, body) = content::of_reply(&resp.headers, resp.body).await?;
        resp.body = body;

        // A step that delivers no page needs only the status and cookies, and a reply that is no
        // page or not 2xx goes on as it is, for the runtime to have judged.
        if ctx.delivers() != Delivers::Page
            || !(200..300).contains(&resp.status)
            || content.kind != Kind::Html
        {
            resp.body = taken_as_sent(resp.body, false, &ctx.notes);
            return Ok(page(resp, content));
        }

        // Held back until judged.
        let Judged { held } = equipment
            .judge
            .hold(
                Reply {
                    status: resp.status,
                    headers: &resp.headers,
                    asked_url: ctx.url(),
                    final_url: &resp.final_url,
                },
                Some(DocumentKind::Sent),
                &mut resp.body,
            )
            .await?;
        // The document fetched is the step's first, which a render shows.
        ctx.notes.judged(1, held.judgement.as_ref());
        let why = match &held.judgement {
            Some(j) if j.is_incomplete() => {
                Some(format!("document is incomplete (rule `{}`)", j.rule))
            }
            None if !ctx.actions().is_empty() => Some("the step acts on the page".to_string()),
            _ => None,
        };
        if let Some(why) = why {
            return self
                .render(LightRender {
                    ctx,
                    equipment,
                    started,
                    opened,
                    resp,
                    held,
                    why: &why,
                })
                .await;
        }
        // Not rendered: the reply is taken as it was sent.
        let rest = std::mem::replace(&mut resp.body, futures::stream::empty().boxed());
        resp.body = taken_as_sent(rest, held.ended, &ctx.notes);

        // A page whose parses read how it looks is read whole here, and the style sheets it links
        // to fetched as the page would: never rendered, nothing else loaded them.
        if ctx.job.sheets && outcome::delivered(resp.status, held.judgement.as_ref()) {
            let rest = std::mem::replace(&mut resp.body, futures::stream::empty().boxed());
            let Held {
                chunks,
                ended,
                judgement,
            } = held;
            let body = whole(
                Held {
                    chunks,
                    ended,
                    judgement: None,
                },
                rest,
            )
            .await?;
            let charset = content::charset(&resp.headers);
            let sheets = read_sheets(
                ctx,
                equipment,
                opened.session.clone(),
                body.clone(),
                charset.as_deref(),
                &resp.final_url,
            )
            .await;
            let mut page = page(resp, content);
            page.judged = Some(Judged {
                held: Held {
                    chunks: vec![body],
                    ended: true,
                    judgement,
                },
            });
            page.sheets = sheets;
            return Ok(page);
        }

        // Judged, it goes on: what was held, and the rest of the download after it.
        let mut page = page(resp, content);
        page.judged = Some(Judged { held });
        Ok(page)
    }
}

/// The style sheets the page `html` at `url`, never rendered, links to, fetched through the step's
/// `session` asked of a request policy of the page's own, and what became of the page's requests
/// noted once they are heard.
async fn read_sheets(
    ctx: &FetchContext,
    equipment: &Equipment,
    session: Arc<dyn HttpSession>,
    html: bytes::Bytes,
    charset: Option<&str>,
    url: &str,
) -> Vec<Sheet> {
    let page = match Url::parse(url) {
        Ok(page) => page,
        Err(err) => {
            ctx.notes.note(format!(
                "the page's style sheets were not read: its address: {err}"
            ));
            return Vec::new();
        }
    };
    let policy = Arc::new(PagePolicy::relay(
        &equipment.judge,
        ctx.url(),
        equipment.store.clone(),
    ));
    let fetching = Fetching::new(session, policy, context_id(&ctx.clock), page);
    let sheets = sheets::read(ctx, html, charset, url, &fetching).await;
    ctx.notes.requests(fetching.done().await);
    sheets
}

/// Load the document, as it was fetched to `draw.url`, in a renderer page behind `draw.relay`, and
/// drive the page (`drive`).
async fn draw(drive: &Drive<'_>, draw: Draw<'_>) -> Result<Look, ScrapeError> {
    let Draw {
        rendering,
        relay,
        url,
        cookies,
        identity,
        fetched_in,
    } = draw;
    let ctx = drive.ctx;
    let proxy = relay.url();
    let mut page = rendering
        .renderer
        .open(RenderRequest {
            proxy: &proxy,
            cookies,
            origin: &ctx.job.site.origin,
            identity,
            clock: ctx.clock,
            notes: ctx.notes.clone(),
        })
        .await?;
    // The page is closed before the step goes on, whatever it came to.
    let drawn = async {
        if !rendering.renderer.lays_out() {
            page.add_page_script(CORRECTIONS).await?;
        }
        // The relay tells the page's requests; the renderer the rest, its commits followed by the
        // relay.
        let mut prepared = drive
            .prepare(page.as_mut(), Runs::Renderer, [], |events| -> PageEvents {
                let told = relay.following(events.filter(|e| {
                    std::future::ready(!matches!(
                        e,
                        PageEvent::RequestSent { .. } | PageEvent::RequestEnded { .. }
                    ))
                }));
                Box::pin(futures::stream::select(told, relay.events()))
            })
            .await?;
        // The document was fetched already: its time to come is the fetch's.
        prepared.watch = prepared.watch.fetched(fetched_in);
        if !rendering.renderer.lays_out() {
            prepared.watch = prepared.watch.without_layout();
        }
        // Bounded by the step alone: its deadline's failure is the runner's.
        page.goto(url, ctx.deadline).await?;
        let part = LightPart { relay: &*relay };
        drive.drive(&part, page.as_mut(), prepared).await
    }
    .await;
    page.close().await;
    drawn
}

/// What is the light engine's own in driving its renderer's page (`drive::Part`).
struct LightPart<'a> {
    /// The relay the page's requests go through, which holds the reply of the document the page
    /// shows.
    relay: &'a OpenRelay,
}

#[async_trait]
impl Part for LightPart<'_> {
    type Page = dyn RenderPage;
    type Handed = Look;

    /// The reply of the document the page last committed, as the relay got it
    /// ([`OpenRelay::landed`]).
    async fn reply(&self, _: &Self::Page) -> Result<DocumentResponse, ScrapeError> {
        Ok(self.relay.landed())
    }

    /// The page failing on its own is a page the renderer could not render: a heavy scraper takes
    /// it.
    fn failure(&self, failing: Failing) -> ScrapeError {
        render_failed(match failing {
            Failing::Stuck => "the page responded to nothing past its time",
            Failing::Gone => "the page went away",
            Failing::ErrorPage(_) => "the page went to a document it showed its own error page for",
        })
    }

    /// The site's reply only: a document the relay answered itself is the relay's or the exit's,
    /// whatever the renderer tells of it.
    fn sites_reply<'f>(&self, failure: &'f DocumentFailure) -> Option<&'f HeaderMap> {
        failure
            .bodyless
            .as_ref()
            .filter(|_| self.relay.site_answered(&failure.url))
    }

    /// What is still on its way is cut before the page is read, and what the page asks until the
    /// read is answered is held ([`OpenRelay::cut`]): the page is read as it stands, nothing
    /// reaching it meanwhile but the cut's failures.
    async fn read<R: Send>(&self, read: impl Future<Output = R> + Send) -> R {
        let _reading = self.relay.cut();
        read.await
    }

    /// What the page asked while it was read goes as it goes on ([`OpenRelay::go_on`]).
    fn goes_on(&self) {
        self.relay.go_on();
    }

    /// The page as it was judged.
    async fn hand_over(
        &self,
        _: &mut Self::Page,
        look: Look,
        _: Watched<'_>,
    ) -> Result<Look, ScrapeError> {
        Ok(look)
    }
}

#[async_trait]
impl ScrapeEngine for LightEngine {
    fn declaration(&self) -> Declaration {
        let renders = self.rendering.as_ref().map(|r| r.acts.as_slice());
        declaration(renders)
    }

    fn concurrency(&self) -> Capacity {
        self.steps.clone()
    }

    fn warm(&self) -> Vec<WarmKey> {
        self.kept.keys()
    }

    fn warm_changes(&self) -> Changes {
        self.kept.changes()
    }

    /// Its renderer, when it has one; with none, nothing apart from its process.
    async fn reach(&self) -> Result<(), ScrapeError> {
        match &self.rendering {
            Some(rendering) => rendering.renderer.reach().await,
            None => Ok(()),
        }
    }

    async fn shutdown(&self) {
        if let Some(rendering) = &self.rendering {
            rendering.renderer.close().await;
        }
    }

    /// The light engine has no solver units of its own ([`ScrapeEngine::solvers`]).
    async fn fetch(
        &self,
        ctx: &FetchContext,
        equipment: &Equipment,
    ) -> Result<FetchedPage, ScrapeError> {
        let connections = self.connections(ctx)?;
        let mut page = self.fetch_page(ctx, equipment, connections.as_ref()).await?;
        self.keep_on_success(ctx, connections, &mut page);
        Ok(page)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/light/mod.rs"]
mod tests;
