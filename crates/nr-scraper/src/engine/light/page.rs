//! The light engine's page: a renderer's page over CDP ([`crate::engine::cdp::CdpPage`]), for one
//! render, in a context of its own behind the render's relay, with the step's cookies.

use async_trait::async_trait;
use cdp_pilot::Link;
use tokio::time::Instant;

use super::render::{RenderFailures, RenderPage, RenderRequest, Tab};
use crate::engine::cdp::{CdpPage, ContextGuard, Side};
use crate::engine::cdp::{agent, storage};
use crate::interfaces::ScrapeError;

/// A renderer's side of its page.
pub struct Rendering {
    failures: RenderFailures,
}

impl std::fmt::Debug for Rendering {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rendering").finish_non_exhaustive()
    }
}

impl Side for Rendering {
    fn failure(&self, what: &str, err: cdp_pilot::Error) -> ScrapeError {
        self.failures.failure(what, err)
    }

    /// The renderer's error page is a document it could not render.
    fn error_page(&self) -> Result<(), ScrapeError> {
        Err(self.failures.refused("navigate", "the page got no reply"))
    }
}

/// A page of the light engine's renderer.
pub type LightPage = CdpPage<Rendering>;

/// A renderer's page: a context of its own behind the request's proxy, told the request's identity,
/// with its cookies, in `tab`, which the context gives back once it is gone ([`ContextGuard`]):
/// one whose page was not made, or not made ready, is disposed as it is dropped.
pub(super) async fn open(
    link: Link,
    req: &RenderRequest<'_>,
    failures: RenderFailures,
    tab: Tab,
) -> Result<LightPage, ScrapeError> {
    let context = ContextGuard::render(link, req.proxy, tab)
        .await
        .map_err(|e| failures.failure("browser context", e))?;
    let page = context
        .context()
        .new_page()
        .await
        .map_err(|e| failures.failure("new page", e))?;
    let page = CdpPage::new(page, context, Rendering { failures });
    // The page's scripts see who its requests say it is, or it is not rendered.
    let agent =
        agent::to_agent(req.identity).map_err(|e| ScrapeError::engine("the identity told", e))?;
    page.page()
        .set_user_agent(&agent)
        .await
        .map_err(|e| page.failure("user agent", e))?;
    // The page renders with the step's cookies or not at all.
    storage::plant(
        storage::Jar::Page(page.page()),
        req.cookies,
        req.origin,
        req.clock,
    )
    .await
    .map_err(|e| page.unplanted(e))?;
    Ok(page)
}

#[async_trait]
impl RenderPage for LightPage {
    /// A document committed is the one asked: the renderer's error page is refused
    /// ([`Rendering::error_page`]).
    async fn goto(&mut self, url: &str, until: Instant) -> Result<(), ScrapeError> {
        CdpPage::goto(self, url, until).await.map(drop)
    }

    async fn add_page_script(&mut self, source: &str) -> Result<(), ScrapeError> {
        self.page()
            .add_page_script(source)
            .await
            .map(|_| ())
            .map_err(|e| self.failure("page script", e))
    }

    async fn close(self: Box<Self>) {
        CdpPage::close(*self).await;
    }
}
