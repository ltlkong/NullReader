//! The heavy engine's page ([`HeavyPage`]).

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cdp_pilot::{Commit, DocumentResponses, Link, Permission, Posts, Window};
use nr_shared::machine::Place;
use nr_shared::model::Format;
use nr_shared::time::Clock;
use serde::Deserialize;
use tokio::time::Instant;

use async_trait::async_trait;

use super::SCREENSHOT;
use crate::engine::cdp::{CdpPage, ContextGuard, Interceptor, Meter, Side, navigate, storage};
use crate::engine::heavy::BrowserPage;
use crate::engine::live::DocumentResponse;
use crate::engine::requests::RequestPolicy;
use crate::interfaces::bundle::{Brand, BrowserReport, ClientHints, SessionBundle, SessionState};
use crate::interfaces::tool::{Geolocation, NewPage};
use crate::interfaces::{EngineNotes, ScrapeError, Traffic};
use crate::net::forward::{BrowserProxy, WayWatch};

/// Parking navigates to `about:blank`; a page that cannot do that quickly is not worth keeping. A
/// fixed bound, as the step is over: parking is off the step's path, so no deadline of a step
/// bounds it, and the page is closed when it runs out.
const BLANK_TIMEOUT: Duration = Duration::from_secs(5);

/// The platform and high-entropy client hints the page is told (only a secure context is), and the
/// platform `navigator` reads.
const HINTS: &str = "navigator.userAgentData.getHighEntropyValues(['architecture', 'bitness', \
                     'fullVersionList', 'model', 'platformVersion', 'wow64', 'formFactors'])\
                     .then((hints) => ({ ...hints, navigatorPlatform: navigator.platform }))";

/// What [`HINTS`] answers.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hints {
    platform: String,
    navigator_platform: String,
    architecture: String,
    bitness: String,
    full_version_list: Vec<Brand>,
    model: String,
    platform_version: String,
    wow64: bool,
    #[serde(default)]
    form_factors: Vec<String>,
}

/// A browser's side of its page.
pub struct Browsing {
    documents: DocumentResponses,
    posts: Posts,
    interceptor: Interceptor,
    meter: Meter,
}

impl std::fmt::Debug for Browsing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Browsing")
            .field("documents", &self.documents)
            .field("posts", &self.posts)
            .finish_non_exhaustive()
    }
}

impl Side for Browsing {
    /// Every failure of the browser is the engine's.
    fn failure(&self, what: &str, err: cdp_pilot::Error) -> ScrapeError {
        ScrapeError::engine(what, err)
    }

    /// What the browser said of it, a timeout, or the engine's.
    fn navigation_failed(&self, err: cdp_pilot::Error) -> ScrapeError {
        navigate::cdp_error(err)
    }

    fn documents(&self) -> Option<&DocumentResponses> {
        Some(&self.documents)
    }

    fn posts(&self) -> Option<&Posts> {
        Some(&self.posts)
    }
}

/// A page of the heavy engine's browser.
pub type HeavyPage = CdpPage<Browsing>;

/// A page in a context of its own behind `proxy` (its id made by the step's `clock`), in a window of
/// its own as `window` gives, told it has the focus, as a person's window in front is
/// ([`cdp_pilot::Context::new_window`]), its documents' responses and posts followed, its replies'
/// bodies kept to be read, its requests answered by `policy`, and what it sends and receives
/// counted into `traffic`, holding `place` among the open pages until its context is gone
/// ([`ContextGuard`]): one whose page was not made, or not made ready, is disposed as it is dropped.
pub(super) async fn open(
    link: Link,
    window: Window,
    proxy: Option<BrowserProxy>,
    policy: Arc<dyn RequestPolicy>,
    traffic: Traffic,
    clock: &Clock,
    place: Option<Place>,
) -> Result<HeavyPage, ScrapeError> {
    let context = ContextGuard::browser(link, proxy, clock, place)
        .await
        .map_err(|e| ScrapeError::engine("create browser context", e))?;
    let page = context
        .context()
        .new_window(window)
        .await
        .map_err(|e| ScrapeError::engine("open page", e))?;
    let documents = page
        .watch_documents()
        .await
        .map_err(|e| ScrapeError::engine("watch responses", e))?;
    let posts = page
        .follow_posts()
        .await
        .map_err(|e| ScrapeError::engine("follow posts", e))?;
    page.buffer_replies()
        .await
        .map_err(|e| ScrapeError::engine("buffer replies", e))?;
    let meter = Meter::start(&page)
        .await
        .map_err(|e| ScrapeError::engine("traffic", e))?;
    meter.count_into(Some(traffic));
    let id = context.id().unwrap_or_default().to_string();
    let interceptor = Interceptor::start(&page, policy, id, meter.served())
        .await
        .map_err(|e| ScrapeError::engine("interception", e))?;
    Ok(CdpPage::new(
        page,
        context,
        Browsing {
            documents,
            posts,
            interceptor,
            meter,
        },
    ))
}

#[async_trait]
impl NewPage for HeavyPage {
    async fn set_timezone(&mut self, zone: &str) -> Result<(), ScrapeError> {
        CdpPage::set_timezone(self, zone).await
    }

    async fn set_geolocation(&mut self, position: Geolocation) -> Result<(), ScrapeError> {
        self.context()
            .context()
            .grant(Permission::Geolocation)
            .await
            .map_err(|e| self.failure("geolocation permission", e))?;
        self.page()
            .set_geolocation(cdp_pilot::Geolocation {
                latitude: position.latitude,
                longitude: position.longitude,
                accuracy: position.accuracy,
            })
            .await
            .map_err(|e| self.failure("geolocation", e))
    }
}

#[async_trait]
impl BrowserPage for HeavyPage {
    fn generation(&self) -> u64 {
        self.context().link().generation()
    }

    fn hold(&mut self, place: Place) {
        self.context_mut().hold(place);
    }

    fn vacate(&mut self) {
        self.context_mut().vacate();
    }

    async fn prepare(
        &mut self,
        policy: Arc<dyn RequestPolicy>,
        traffic: Traffic,
        deadline: Instant,
    ) -> Result<(), ScrapeError> {
        if let Some(forwarded) = self.context().forwarded() {
            forwarded.serves_until(deadline);
        }
        self.side().meter.count_into(Some(traffic));
        let reset = self.side_mut().interceptor.reset(policy).await;
        reset.map_err(|e| self.failure("interception", e))
    }

    async fn apply_session(
        &mut self,
        session: &SessionBundle,
        clock: Clock,
    ) -> Result<(), ScrapeError> {
        let jar = storage::Jar::Context(self.context().context());
        storage::plant(jar, session.cookies(), &session.manifest.origin, clock)
            .await
            .map_err(|e| self.unplanted(e))
    }

    async fn goto(&mut self, url: &str, until: Instant) -> Result<Commit, ScrapeError> {
        CdpPage::goto(self, url, until).await
    }

    fn watch_way(&self, url: &str, notes: &EngineNotes) -> Option<WayWatch> {
        self.context()
            .forwarded()
            .and_then(|forwarded| forwarded.watch_way(url, notes))
    }

    async fn response(&self) -> Result<Option<DocumentResponse>, ScrapeError> {
        self.side()
            .documents
            .latest(self.page())
            .await
            .map(|response| response.map(navigate::document_response))
            .map_err(|e| self.failure("document response", e))
    }

    /// Read once the document's load came, by its request.
    async fn sent_body(&mut self) -> Result<Bytes, ScrapeError> {
        self.loaded().await?;
        let response = self
            .side()
            .documents
            .latest(self.page())
            .await
            .map_err(|e| self.failure("document response", e))?
            .ok_or_else(|| {
                ScrapeError::engine(
                    "reply body",
                    "the browser recorded no response for the page's document",
                )
            })?;
        self.page()
            .reply_body(&response.request)
            .await
            .map_err(|e| self.failure("reply body", e))
    }

    /// The screenshot, as `shot` takes it, by `until`.
    async fn output(&mut self, format: &Format, until: Instant) -> Result<Bytes, ScrapeError> {
        if *format != SCREENSHOT.format {
            return Err(ScrapeError::engine(
                "output",
                format!("{format} is not an output of this browser"),
            ));
        }
        self.screenshot(until).await
    }

    async fn session_state(&mut self) -> Result<SessionState, ScrapeError> {
        let mut state = SessionState {
            cookies: storage::get_cookies(self.context().context())
                .await
                .map_err(|err| self.failure("read cookies", err))?,
            ..SessionState::default()
        };
        let storage = storage::read_local_storage(self.page())
            .await
            .map_err(|err| self.failure("read localStorage", err))?;
        if !storage.entries.is_empty() {
            state.local_storage.insert(storage.origin, storage.entries);
        }
        Ok(state)
    }

    /// The product and version from `Browser.getVersion`, the rest from the page's client hints
    /// API, in the package's isolated world.
    async fn report(&mut self) -> Result<BrowserReport, ScrapeError> {
        let version = self
            .page()
            .browser()
            .version()
            .await
            .map_err(|err| self.failure("Browser.getVersion", err))?;
        let Some((product, version)) = version.product.split_once('/') else {
            return Err(ScrapeError::engine(
                "Browser.getVersion",
                format!("unexpected product `{}`", version.product),
            ));
        };
        let hints: Hints = self
            .page()
            .evaluate(HINTS)
            .await
            .map_err(|err| self.failure("client hints", err))?;
        Ok(BrowserReport {
            product: product.to_string(),
            version: version.to_string(),
            platform: hints.platform,
            navigator_platform: hints.navigator_platform,
            client_hints: ClientHints {
                architecture: hints.architecture,
                bitness: hints.bitness,
                full_version_list: hints.full_version_list,
                model: hints.model,
                platform_version: hints.platform_version,
                wow64: hints.wow64,
                form_factors: hints.form_factors,
            },
        })
    }

    /// This page alone accepts any certificate ([`cdp_pilot::Page::accept_any_certificate`]).
    async fn accept_any_certificate(&mut self) -> Result<(), ScrapeError> {
        self.page()
            .accept_any_certificate()
            .await
            .map_err(|e| self.failure("accept certificates", e))
    }

    /// `about:blank` drops the site's DOM, JS heap, timers and sockets of the document (no CPU
    /// while parked) but keeps what makes the context warm.
    async fn idle(&mut self) -> bool {
        self.side().meter.count_into(None);
        self.blank(BLANK_TIMEOUT).await
    }

    async fn close(self) {
        CdpPage::close(self).await;
    }
}
