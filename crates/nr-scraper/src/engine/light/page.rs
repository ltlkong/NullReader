//! The light engine's page: a renderer's page over CDP ([`crate::engine::cdp::CdpPage`]), for one
//! render, in a context of its own behind the render's relay, with the step's cookies.

use async_trait::async_trait;
use cdp_pilot::{Commit, Link, SetCookie};

use super::render::{RenderFailures, RenderPage, RenderRequest, Tab};
use crate::engine::cdp::{CdpPage, ContextGuard, Side};
use crate::engine::cdp::{agent, storage};
use crate::interfaces::ScrapeError;

/// A renderer's side of its page.
pub struct Rendering {
    failures: RenderFailures,
    tab: Tab,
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

    fn retired(&mut self) {
        self.tab.retire();
    }
}

/// A page of the light engine's renderer.
pub type LightPage = CdpPage<Rendering>;

/// A renderer's page: a context of its own behind the request's proxy, told the request's identity,
/// with its cookies, in `tab`.
pub(super) async fn open(
    link: Link,
    req: &RenderRequest<'_>,
    failures: RenderFailures,
    mut tab: Tab,
) -> Result<LightPage, ScrapeError> {
    let context = ContextGuard::render(link, req.proxy)
        .await
        .map_err(|e| failures.failure("browser context", e))?;
    let page = match context.context().new_page().await {
        Ok(page) => page,
        Err(e) => {
            // The tab is given back (dropped last) once the context is gone, and retired when it is
            // not.
            if let Err(err) = context.dispose().await {
                tracing::warn!(error = %nr_shared::error::chain(&err), "a renderer's browser context was not disposed");
                tab.retire();
            }
            return Err(failures.failure("new page", e));
        }
    };
    let page = CdpPage::new(page, context, Rendering { failures, tab });
    // The page's scripts see who its requests say it is, or it is not rendered.
    let agent =
        agent::to_agent(req.identity).map_err(|e| ScrapeError::engine("the identity told", e))?;
    page.page()
        .set_user_agent(&agent)
        .await
        .map_err(|e| page.failure("user agent", e))?;
    if !req.cookies.is_empty() {
        // The page renders with the step's cookies or not at all.
        let cookies: Vec<SetCookie> = req
            .cookies
            .iter()
            .map(|c| storage::to_param(c, req.origin))
            .collect();
        page.page()
            .set_cookies(&cookies)
            .await
            .map_err(|e| page.failure("set cookies", e))?;
    }
    Ok(page)
}

#[async_trait]
impl RenderPage for LightPage {
    /// The renderer's own navigation, unbounded but by the step.
    async fn goto(&mut self, url: &str) -> Result<(), ScrapeError> {
        if self.go(url).await? == Commit::ErrorPage {
            return Err(self
                .side()
                .failures
                .refused("navigate", "the page got no reply"));
        }
        Ok(())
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
