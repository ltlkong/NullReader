//! The page as the browser draws it: CDP's screencast, a frame each time the browser composes one.

use std::sync::Arc;

use base64::prelude::{BASE64_STANDARD, Engine as _};
use chromey::cdp::browser_protocol::page::{
    EventScreencastFrame, ScreencastFrameAckParams, StartScreencastFormat, StartScreencastParams,
    StopScreencastParams,
};
use futures::StreamExt;
use tokio::sync::watch;

use super::Page;
use crate::error::{Result, chain};

/// A frame the browser drew of the page's view.
#[derive(Debug, Clone)]
pub struct ScreencastFrame {
    /// A PNG image.
    pub png: Arc<[u8]>,
    /// The view's width in CSS pixels: the image's width over it is how many of its pixels a CSS
    /// pixel is.
    pub view_width: f64,
}

impl Page {
    /// The page as the browser draws it from now on.
    ///
    /// # Errors
    /// `Error::Transport` when the connection is gone, `Error::Timeout` when the browser does not
    /// answer in time, `Error::Unsupported` when it does not implement `Page.startScreencast`,
    /// `Error::Refused` when it refuses it.
    pub async fn screencast(&self) -> Result<watch::Receiver<Option<ScreencastFrame>>> {
        let page = self.session.page.clone();
        let mut frames = page.event_listener::<EventScreencastFrame>().await?;
        self.send(StartScreencastParams {
            format: Some(StartScreencastFormat::Png),
            every_nth_frame: Some(1),
            ..Default::default()
        })
        .await?;
        let (drawn, receiver) = watch::channel(None);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = drawn.closed() => break,
                    frame = frames.next() => {
                        let Some(frame) = frame else { break };
                        if let Err(err) = page.execute(ScreencastFrameAckParams::new(frame.session_id)).await {
                            tracing::warn!(error = %chain(&err), "a screencast frame was not acknowledged: the screencast ends");
                            break;
                        }
                        match BASE64_STANDARD.decode(&frame.data.0) {
                            Ok(png) => {
                                drawn.send_replace(Some(ScreencastFrame {
                                    png: png.into(),
                                    view_width: frame.metadata.device_width,
                                }));
                            }
                            Err(err) => {
                                tracing::warn!(error = %chain(&err), "a screencast frame is no image: the screencast ends");
                                break;
                            }
                        }
                    }
                }
            }
            if let Err(err) = page.execute(StopScreencastParams::default()).await {
                tracing::warn!(error = %chain(&err), "the screencast was not stopped");
            }
        });
        Ok(receiver)
    }
}
