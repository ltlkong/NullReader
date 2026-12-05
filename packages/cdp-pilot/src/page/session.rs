//! A page's CDP session: where its commands go.

use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use chromey::Command;
use chromey::cdp::browser_protocol::page::FrameId;
use chromey::cdp::browser_protocol::target::{
    AttachToTargetParams, DetachFromTargetParams, EventDetachedFromTarget,
    EventReceivedMessageFromTarget, SessionId, TargetId,
};
use futures::StreamExt;
use serde::Deserialize;

use super::frames::SendMessageToTarget;
use crate::browser::Browser;
use crate::error::{Error, Result, chain};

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

/// A cross-site frame's own session.
pub(crate) struct FrameSession {
    browser: Browser,
    frame: FrameId,
    session: SessionId,
    /// The id of the last command sent.
    sent: AtomicU64,
}

/// A message of a frame's session: an answer has an id, an event none.
#[derive(Deserialize)]
struct Answer {
    id: Option<u64>,
    #[serde(default)]
    result: serde_json::Value,
    error: Option<serde_json::Value>,
}

impl FrameSession {
    /// A session of `frame`'s target.
    pub(crate) async fn attach(browser: &Browser, frame: &FrameId) -> Result<Self> {
        let attach = AttachToTargetParams::builder()
            .target_id(TargetId::new(frame.inner().clone()))
            .flatten(false)
            .build()
            .map_err(Error::Other)?;
        let session = browser.call(attach).await?.session_id;
        Ok(Self {
            browser: browser.clone(),
            frame: frame.clone(),
            session,
            sent: AtomicU64::new(0),
        })
    }

    /// The session let go of.
    pub(crate) async fn detach(self) {
        let detach = DetachFromTargetParams {
            session_id: Some(self.session),
        };
        if let Err(err) = self.browser.call(detach).await {
            tracing::warn!(error = %chain(&err), "a frame's session was not detached");
        }
    }
}

#[async_trait]
impl Session for FrameSession {
    /// The answer to `cmd`, as the frame's session sends it back.
    async fn call<C>(&self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send,
    {
        let cdp = self.browser.cdp();
        // Listening before anything is sent: no answer can come first.
        let mut answers = cdp
            .event_listener::<EventReceivedMessageFromTarget>()
            .await?;
        let mut detached = cdp.event_listener::<EventDetachedFromTarget>().await?;
        let id = self.sent.fetch_add(1, Ordering::Relaxed) + 1;
        let method = cmd.identifier();
        let message = serde_json::json!({ "id": id, "method": method, "params": cmd });
        self.browser
            .call(SendMessageToTarget {
                message: message.to_string(),
                session_id: self.session.inner().clone(),
            })
            .await?;
        loop {
            tokio::select! {
                Some(answered) = answers.next() => {
                    if answered.session_id != self.session {
                        continue;
                    }
                    let Ok(answer) = serde_json::from_str::<Answer>(&answered.message) else {
                        continue;
                    };
                    if answer.id != Some(id) {
                        continue;
                    }
                    return match answer.error {
                        Some(error) => Err(self
                            .browser
                            .noted(&method, Error::refused(serde_json::from_value(error)?))),
                        None => Ok(C::response_from_value(answer.result)?),
                    };
                }
                Some(gone) = detached.next() => {
                    if gone.session_id == self.session {
                        return Err(Error::Gone("the frame's session ended".into()));
                    }
                }
                else => return Err(Error::Message("the browser's events ended".into())),
            }
        }
    }

    async fn main_frame(&self) -> Result<FrameId> {
        Ok(self.frame.clone())
    }
}
