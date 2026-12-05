//! A picture of the page: `Page.captureScreenshot` of a document region as PNG, one image pixel per
//! CSS pixel.

use base64::prelude::{BASE64_STANDARD, Engine as _};
use chromey::cdp::browser_protocol::dom::{GetDocumentParams, Node};
use chromey::cdp::browser_protocol::page::{
    CaptureScreenshotFormat, CaptureScreenshotParams, FrameId, Viewport,
};
use chromey::cdp::browser_protocol::target::{
    ActivateTargetParams, AttachToTargetParams, DetachFromTargetParams, EventDetachedFromTarget,
    EventReceivedMessageFromTarget, TargetId,
};
use futures::StreamExt;
use serde::Deserialize;

use super::Page;
use super::frames::SendMessageToTarget;
use super::session::Session;
use crate::browser::Browser;
use crate::error::{Error, Result, chain};

/// The address of the document the browser shows in place of one whose load failed.
const ERROR_PAGE: &str = "chrome-error:";

/// A region of the page, CSS pixels from the top left of its document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clip {
    /// From the document's left.
    pub x: f64,
    /// From the document's top.
    pub y: f64,
    /// Its width.
    pub width: f64,
    /// Its height.
    pub height: f64,
}

impl Page {
    /// The region `clip` of the page as a PNG image, one image pixel a CSS pixel.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Target.activateTarget` or `Page.captureScreenshot`, [`Error::Refused`] when it refuses
    /// either.
    pub async fn capture(&self, clip: Clip, beyond_view: bool) -> Result<Vec<u8>> {
        let target = self.session.page.target_id().clone();
        self.send(ActivateTargetParams::new(target)).await?;
        let shot = self
            .session
            .call(CaptureScreenshotParams {
                format: Some(CaptureScreenshotFormat::Png),
                clip: Some(Viewport {
                    x: clip.x,
                    y: clip.y,
                    width: clip.width,
                    height: clip.height,
                    scale: 1.0,
                }),
                capture_beyond_viewport: Some(beyond_view),
                ..Default::default()
            })
            .await?;
        BASE64_STANDARD
            .decode(&shot.data.0)
            .map_err(|e| Error::Other(format!("screenshot: {e}")))
    }

    /// The values of `attribute` on the page's frame elements that carry it whose frame shows the
    /// browser's error page in place of its document (see the module).
    ///
    /// # Errors
    /// The page's tree not read (`DOM.getDocument`).
    pub async fn failed_frames(&self, attribute: &str) -> Result<Vec<String>> {
        let document = self
            .session
            .call(GetDocumentParams {
                depth: Some(-1),
                pierce: Some(true),
            })
            .await?
            .root;
        let mut failed = Vec::new();
        for (mark, drawn) in marked(&document, attribute) {
            let error_page = match drawn {
                Drawn::Here(url) => url.is_some_and(|u| u.starts_with(ERROR_PAGE)),
                Drawn::Elsewhere(frame) => shows_error_page(&self.session.browser, &frame).await?,
            };
            if error_page {
                failed.push(mark);
            }
        }
        Ok(failed)
    }
}

/// Where a frame's document is drawn.
#[derive(Debug, PartialEq)]
enum Drawn {
    /// By the page's process: the document's address, as the tree holds it.
    Here(Option<String>),
    /// By another process: the frame, a target of its own.
    Elsewhere(FrameId),
}

/// The frame elements under `document` that carry `attribute`.
fn marked(document: &Node, attribute: &str) -> Vec<(String, Drawn)> {
    let mut found = Vec::new();
    let mut stack = vec![document];
    while let Some(node) = stack.pop() {
        let mark = node.attributes.as_ref().and_then(|pairs| {
            pairs
                .chunks(2)
                .find(|pair| pair[0] == attribute)
                .and_then(|pair| pair.get(1).cloned())
        });
        if let Some(mark) = mark.filter(|_| matches!(node.local_name.as_str(), "iframe" | "frame"))
        {
            match (&node.content_document, &node.frame_id) {
                (Some(inner), _) => found.push((mark, Drawn::Here(inner.document_url.clone()))),
                (None, Some(frame)) => found.push((mark, Drawn::Elsewhere(frame.clone()))),
                (None, None) => {}
            }
        }
        stack.extend(node.content_document.as_deref());
        stack.extend(node.shadow_roots.iter().flatten());
        stack.extend(node.children.iter().flatten());
    }
    found
}

/// A message of a frame's session: an answer has an id, an event none.
#[derive(Deserialize)]
struct Answer {
    id: Option<u64>,
    #[serde(default)]
    result: serde_json::Value,
    error: Option<serde_json::Value>,
}

/// Whether the frame tree `Page.getFrameTree` answered is an error page's.
fn is_error_page(answered: &serde_json::Value) -> bool {
    answered
        .pointer("/frameTree/frame/unreachableUrl")
        .is_some_and(|url| !url.is_null())
}

/// Whether `frame`, drawn by another process, shows the browser's error page.
async fn shows_error_page(browser: &Browser, frame: &FrameId) -> Result<bool> {
    let cdp = browser.cdp();
    // Listening before anything is sent: no answer can come first.
    let mut answers = cdp
        .event_listener::<EventReceivedMessageFromTarget>()
        .await?;
    let mut detached = cdp.event_listener::<EventDetachedFromTarget>().await?;
    let attach = AttachToTargetParams::builder()
        .target_id(TargetId::new(frame.inner().clone()))
        .flatten(false)
        .build()
        .map_err(Error::Other)?;
    let attached = match browser.call(attach).await {
        Ok(attached) => attached,
        // No such target any more: the frame went away.
        Err(Error::Gone(_)) => return Ok(false),
        Err(err) => return Err(err),
    };
    let session = attached.session_id;
    let message = serde_json::json!({ "id": 1, "method": "Page.getFrameTree", "params": {} });
    let sent = browser
        .call(SendMessageToTarget {
            message: message.to_string(),
            session_id: session.inner().clone(),
        })
        .await;
    let shown = match sent {
        Err(err) => Err(err),
        Ok(_) => loop {
            tokio::select! {
                Some(m) = answers.next() => {
                    if m.session_id != session {
                        continue;
                    }
                    match serde_json::from_str::<Answer>(&m.message) {
                        Ok(Answer { id: Some(1), error: None, result }) => break Ok(is_error_page(&result)),
                        Ok(Answer { id: Some(1), error: Some(error), .. }) => {
                            break Err(Error::Message(format!("the frame did not tell its frame tree: {error}")));
                        }
                        _ => {}
                    }
                }
                Some(gone) = detached.next() => {
                    if gone.session_id == session {
                        break Ok(false);
                    }
                }
                else => break Err(Error::Message("the browser's events ended".into())),
            }
        },
    };
    if let Err(err) = browser
        .call(DetachFromTargetParams {
            session_id: Some(session),
        })
        .await
    {
        tracing::warn!(error = %chain(&err), "a frame's session was not detached");
    }
    shown
}

#[cfg(test)]
#[path = "../../tests/unit/page/shot.rs"]
mod tests;
