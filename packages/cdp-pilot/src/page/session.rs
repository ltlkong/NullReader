//! A page's CDP session: where its commands go.

use async_trait::async_trait;
use chromey::Command;
use chromey::cdp::browser_protocol::page::FrameId;

use crate::browser::Browser;
use crate::error::{Error, Result};

/// Where a page's commands go: its own session ([`PageSession`]), or a cross-site frame's
/// ([`super::frame_session::FrameSession`]).
#[async_trait]
pub(crate) trait Session: Send + Sync {
    /// Run `cmd` on the page's session and return its answer.
    async fn call<C>(&self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send;

    /// The page's main frame.
    async fn main_frame(&self) -> Result<FrameId>;
}

/// A page of a connected browser.
pub(crate) struct PageSession {
    pub(crate) page: chromey::Page,
    pub(crate) browser: Browser,
}

#[async_trait]
impl Session for PageSession {
    async fn call<C>(&self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send,
    {
        let method = cmd.identifier();
        match self.page.execute(cmd).await {
            Ok(answer) => Ok(answer.result),
            Err(err) => Err(self.browser.noted(&method, err.into())),
        }
    }

    async fn main_frame(&self) -> Result<FrameId> {
        self.page
            .mainframe()
            .await?
            .ok_or_else(|| Error::Message("page has no main frame".into()))
    }
}
