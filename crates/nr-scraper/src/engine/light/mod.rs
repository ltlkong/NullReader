//! The standard light engine: fetch over HTTP and stream judged documents straight through.

mod config;
mod declaration;
mod error;
mod identity;
mod page;
mod render;
mod traffic;

use std::sync::Arc;
use std::time::Duration;

use crate::content::{self, Content, Kind};
use crate::judge::{DocumentKind, Held, Judged, Reply, Runs};
use async_trait::async_trait;
use bytes::BytesMut;
use futures::StreamExt;
use http::HeaderMap;
use nr_shared::machine::Capacity;
use nr_shared::model::{Delivers, Failure, FailureReason, Route, WaitedOn, WarmKey};
use nr_shared::producer::Declaration;
use nr_shared::registry::Changes;
use tokio::time::Instant;
use url::Url;

pub use self::config::{LightConfig, LightSizes};
pub use self::error::SetupError;
use self::identity::Opened;
pub use self::identity::built_in as built_in_identity;
pub use self::page::LightPage;
pub use self::render::{LightRenderer, RenderPage, RenderRequest, Renderer};
use super::drive::{Drive, Failing, Look, Part, Watched};
use super::requests::PagePolicy;
use super::{Equipment, FetchedPage, Release, ScrapeEngine};
use crate::engine::live::{DocumentFailure, DocumentResponse, PageEvent, PageEvents};
use crate::interfaces::bundle::{BrowserIdentity, Cookie};
use crate::interfaces::helpers::AbortOnDrop;
use crate::interfaces::tool::{HttpClient, HttpRequest, HttpResponse};
use crate::interfaces::{FetchContext, ScrapeError};
pub use crate::net::relay::RelayConfig;
use crate::net::relay::{Document, OpenRelay, Relay, response_headers};
use crate::warm::{RecentWarm, spawn_sweeper};

/// What a page in a renderer that lays nothing out is given in its main world before its own
/// scripts, the renderer's faults corrected.
const CORRECTIONS: &str = include_str!("corrections.js");

/// The standard light engine (see the module): an HTTP client, and a renderer when the scraper has
/// one.
pub struct LightEngine {
    http: Box<dyn HttpClient>,
    rendering: Option<Rendering>,
    /// Steps at once ([`ScrapeEngine::concurrency`]).
    steps: Capacity,
    /// Origins fetched successfully while their connection is still kept open.
    warm: Arc<RecentWarm>,
    _sweeper: AbortOnDrop<()>,
}

impl std::fmt::Debug for LightEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightEngine")
            .field("steps", &self.steps)
            .field("warm", &self.warm)
            .finish_non_exhaustive()
    }
}

/// The renderer and the relay its pages go through.
struct Rendering {
    renderer: Box<dyn Renderer>,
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

fn render_failed(message: impl Into<String>) -> ScrapeError {
    Failure::new(FailureReason::RenderFailed, message).into()
}

impl LightEngine {
    /// Assembles a light scraper with `sizes` (`RuntimeConfig::sizes`).
    ///
    /// # Errors
    /// [`SetupError`] when the HTTP client cannot reproduce the built-in identity, or a renderer is
    /// given without `light.relay`, or the relay's host does not resolve or its CA certificate or
    /// key cannot be read or used.
    pub fn new(
        http: impl HttpClient,
        renderer: Option<Box<dyn Renderer>>,
        cfg: LightConfig,
        sizes: LightSizes,
    ) -> Result<Self, SetupError> {
        identity::check(&http)?;
        let rendering = match renderer {
            Some(renderer) => {
                let relay = cfg.relay.as_ref().ok_or_else(|| {
                    SetupError::new(
                        "a renderer needs light.relay (host, ca_cert, ca_key): \
                         every request of a rendered page goes through the relay",
                    )
                })?;
                Some(Rendering {
                    renderer,
                    relay: Relay::load(relay)?,
                })
            }
            None => None,
        };
        let warm = Arc::new(RecentWarm::new(http.keep_alive(), sizes.warm_origins));
        let sweeper = AbortOnDrop(spawn_sweeper(Arc::downgrade(&warm)));
        Ok(Self {
            http: Box::new(http),
            rendering,
            steps: sizes.steps,
            warm,
            _sweeper: sweeper,
        })
    }

    /// A warm route's step runs on the connection kept to its origin through its exit, and its
    /// record says so.
    fn warm_route(&self, ctx: &FetchContext) -> Result<(), ScrapeError> {
        if !matches!(ctx.job.route, Route::Warm { .. }) {
            return Ok(());
        }
        if !self.warm.holds(&ctx.job.site.origin, ctx.proxy()) {
            return Err(Failure::new(
                FailureReason::NoParkedPage,
                format!(
                    "no connection to {} is kept through its exit",
                    ctx.job.site.origin
                ),
            )
            .into());
        }
        ctx.notes.warm();
        Ok(())
    }

    /// Keep the step's origin warm through its exit once the runtime reports success, unless it
    /// carried a session.
    fn warm_on_success(&self, ctx: &FetchContext, page: &mut FetchedPage) {
        if ctx.session.is_some() {
            return;
        }
        let (warm, key) = (self.warm.clone(), ctx.warm_key());
        page.release = Some(Release::new(move |ok| {
            if ok {
                warm.touch(key);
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
            body: mut rest,
        } = resp;
        // The page starts from the document already downloading: the rest of it is read, never
        // fetched again.
        let mut body = BytesMut::new();
        for chunk in &held.chunks {
            body.extend_from_slice(chunk);
        }
        if !held.ended {
            while let Some(chunk) = rest.next().await {
                body.extend_from_slice(&chunk?);
            }
        }
        // How long the document took to come.
        let fetched_in = started.elapsed();
        let mut url = Url::parse(&final_url).map_err(|e| ScrapeError::engine("document url", e))?;
        url.set_fragment(None);
        let document = Document {
            url,
            status: http::StatusCode::from_u16(status)
                .map_err(|e| ScrapeError::engine("document status", e))?,
            headers: response_headers(&headers),
            body: body.freeze(),
        };
        let reply = DocumentResponse {
            status,
            headers,
            url: final_url,
        };
        let policy = Arc::new(PagePolicy::relay(
            &equipment.judge,
            ctx.url(),
            ctx.actions(),
            rendering.renderer.lays_out(),
            equipment.store.clone(),
        ));
        let mut relay = rendering
            .relay
            .open(
                opened.session.clone(),
                opened.context.clone(),
                ctx.proxy_url(),
                document,
                reply.clone(),
                policy.clone(),
            )
            .await
            .map_err(|e| ScrapeError::engine("relay listener", e))?;
        let rendered_at = Instant::now();
        let cookies = opened.session.state()?.cookies;
        let drive = Drive {
            ctx,
            judge: &equipment.judge,
            acting: &equipment.acting,
            can: rendering.renderer.acts(),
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
        Ok(FetchedPage::judged(
            look.status,
            look.headers,
            look.final_url,
            look.judged,
            headers_at,
        ))
    }

    async fn fetch_page(
        &self,
        ctx: &FetchContext,
        equipment: &Equipment,
    ) -> Result<FetchedPage, ScrapeError> {
        let started = Instant::now();
        self.warm_route(ctx)?;
        let opened = identity::open(ctx, self.http.as_ref())?;
        let mut resp = opened
            .session
            .send(HttpRequest::navigation(ctx.url()))
            .await?;
        ctx.notes.document_came();
        let (content, body) = content::of_reply(&resp.headers, resp.body).await?;
        resp.body = body;

        // A step that delivers no page needs only the status and cookies, and a reply that is no
        // page or not 2xx goes on as it is, for the runtime to have judged.
        if ctx.delivers() != Delivers::Page
            || !(200..300).contains(&resp.status)
            || content.kind != Kind::Html
        {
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
        ctx.notes.judged(held.judgement.as_ref());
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

        // Judged, it goes on: what was held, and the rest of the download after it.
        let mut page = page(resp, content);
        page.judged = Some(Judged { held });
        Ok(page)
    }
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
            deadline: ctx.deadline,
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
        let navigated = tokio::time::timeout_at(ctx.deadline, page.goto(url)).await;
        navigated.map_err(|_| {
            ScrapeError::from(
                Failure::new(
                    FailureReason::Timeout,
                    "the step's time ran out as the renderer navigated",
                )
                .waiting_on(WaitedOn::Site),
            )
        })??;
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

    /// What is still on its way is cut before the page is read.
    fn before_read(&self) {
        self.relay.cut();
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
        let renders = self.rendering.as_ref().map(|r| r.renderer.acts());
        declaration::declaration(renders)
    }

    fn concurrency(&self) -> Capacity {
        self.steps.clone()
    }

    fn warm(&self) -> Vec<WarmKey> {
        self.warm.keys()
    }

    fn warm_changes(&self) -> Changes {
        self.warm.changes()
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
        let mut page = self.fetch_page(ctx, equipment).await?;
        self.warm_on_success(ctx, &mut page);
        Ok(page)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/light/mod.rs"]
mod tests;
