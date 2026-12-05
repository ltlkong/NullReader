//! What a page sends and receives over the network ([`Crossing`]), from the `Network` domain of the
//! page's session and of each cross-site frame.

use std::pin::Pin;
use std::task::{Context, Poll};

use chromey::cdp::browser_protocol::network::{
    EventDataReceived, EventLoadingFailed, EventLoadingFinished, EventRequestWillBeSentExtraInfo,
    EventWebSocketFrameReceived, EventWebSocketFrameSent,
};
use chromey::cdp::browser_protocol::target::{
    AttachToTargetParams, EventAttachedToTarget, EventDetachedFromTarget,
    EventReceivedMessageFromTarget, EventTargetDestroyed, TargetId,
};
use chromey::listeners::EventStream;
use futures::stream::BoxStream;
use futures::{Stream, StreamExt};
use serde::Deserialize;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use super::frames::SendMessageToTarget;
use crate::browser::Browser;
use crate::error::{Error, Result, chain};
use crate::helpers::AbortOnDrop;

/// Something that crossed the network for the page, as the browser told it.
#[derive(Debug, Clone, PartialEq)]
pub enum Crossing {
    /// A request went out, with the headers the network stack sent, each value a line of its own.
    Sent {
        /// The browser's id of the request.
        id: String,
        /// The headers, each value a line of its own.
        headers: Vec<(String, String)>,
    },
    /// A chunk of a response arrived: its length as received, before any decoding.
    Chunk {
        /// The browser's id of the request.
        id: String,
        /// The chunk's length as received.
        encoded: u64,
    },
    /// A request's response ended: its whole length as received, its head among it.
    Finished {
        /// The browser's id of the request.
        id: String,
        /// The response's whole length as received.
        encoded: u64,
    },
    /// A request failed (`Network.loadingFailed`).
    Failed {
        /// The browser's id of the request.
        id: String,
    },
    /// A WebSocket frame was sent or received: its payload's bytes.
    Frame {
        /// The frame's payload, in bytes.
        bytes: u64,
    },
}

/// What crosses for a page, from when it was asked for.
pub type Crossings = BoxStream<'static, Crossing>;

/// `Network.enable` as a frame's session takes it.
const ENABLE_NETWORK: &str = r#"{"id":1,"method":"Network.enable","params":{"maxTotalBufferSize":0,"maxResourceBufferSize":0,"maxPostDataSize":1}}"#;

/// The bytes of a WebSocket frame's payload as CDP gives it.
fn payload_bytes(opcode: f64, payload: &str) -> u64 {
    if opcode == 1.0 {
        return payload.len() as u64;
    }
    let padding = payload.bytes().rev().take_while(|b| *b == b'=').count();
    ((payload.len() / 4) * 3).saturating_sub(padding) as u64
}

/// A length CDP tells as a number: none below zero.
fn length(told: f64) -> u64 {
    told.max(0.0) as u64
}

/// Headers as CDP gives them, each value a line of its own.
fn header_lines(value: &serde_json::Value) -> Vec<(String, String)> {
    let Some(map) = value.as_object() else {
        return Vec::new();
    };
    map.iter()
        .flat_map(|(name, value)| {
            let value = value.as_str().unwrap_or_default();
            value
                .split('\n')
                .map(move |line| (name.clone(), line.to_string()))
        })
        .collect()
}

/// The page's own session's events, read in the order things happen to a request.
struct PageCrossings {
    sent: EventStream<EventRequestWillBeSentExtraInfo>,
    chunks: EventStream<EventDataReceived>,
    finished: EventStream<EventLoadingFinished>,
    failed: EventStream<EventLoadingFailed>,
    frames_sent: EventStream<EventWebSocketFrameSent>,
    frames_received: EventStream<EventWebSocketFrameReceived>,
}

impl Stream for PageCrossings {
    type Item = Crossing;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Crossing>> {
        let this = self.get_mut();
        let mut ended = false;
        macro_rules! take {
            ($stream:expr, $event:ident => $map:expr) => {
                match Pin::new(&mut $stream).poll_next(cx) {
                    Poll::Ready(Some($event)) => return Poll::Ready(Some($map)),
                    Poll::Ready(None) => ended = true,
                    Poll::Pending => {}
                }
            };
        }
        take!(this.sent, e => Crossing::Sent {
            id: e.request_id.inner().clone(),
            headers: header_lines(e.headers.inner()),
        });
        take!(this.chunks, e => Crossing::Chunk {
            id: e.request_id.inner().clone(),
            encoded: length(e.encoded_data_length as f64),
        });
        take!(this.finished, e => Crossing::Finished {
            id: e.request_id.inner().clone(),
            encoded: length(e.encoded_data_length),
        });
        take!(this.failed, e => Crossing::Failed {
            id: e.request_id.inner().clone(),
        });
        take!(this.frames_sent, e => Crossing::Frame {
            bytes: payload_bytes(e.response.opcode, &e.response.payload_data),
        });
        take!(this.frames_received, e => Crossing::Frame {
            bytes: payload_bytes(e.response.opcode, &e.response.payload_data),
        });
        if ended {
            // The page's session is gone.
            return Poll::Ready(None);
        }
        Poll::Pending
    }
}

/// One event a frame's session sent, as the browser carried it.
#[derive(Debug, Deserialize)]
struct Message {
    method: Option<String>,
    #[serde(default)]
    params: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    request_id: String,
    #[serde(default)]
    headers: serde_json::Value,
    #[serde(default)]
    encoded_data_length: f64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SocketFrame {
    response: Payload,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Payload {
    opcode: f64,
    payload_data: String,
}

/// What a message of a frame's session tells crossed; none for one that is no such event.
fn crossing_of(message: &str) -> Option<Crossing> {
    let message: Message = match serde_json::from_str(message) {
        Ok(message) => message,
        Err(err) => {
            tracing::warn!(error = %chain(&err), "a frame's message is no CDP message");
            return None;
        }
    };
    let method = message.method?;
    let read = |method: &str| -> serde_json::Result<Option<Crossing>> {
        let params = message.params.clone();
        Ok(Some(match method {
            "Network.requestWillBeSentExtraInfo" => {
                let r: Request = serde_json::from_value(params)?;
                Crossing::Sent {
                    id: r.request_id,
                    headers: header_lines(&r.headers),
                }
            }
            "Network.dataReceived" => {
                let r: Request = serde_json::from_value(params)?;
                Crossing::Chunk {
                    id: r.request_id,
                    encoded: length(r.encoded_data_length),
                }
            }
            "Network.loadingFinished" => {
                let r: Request = serde_json::from_value(params)?;
                Crossing::Finished {
                    id: r.request_id,
                    encoded: length(r.encoded_data_length),
                }
            }
            "Network.loadingFailed" => {
                let r: Request = serde_json::from_value(params)?;
                Crossing::Failed { id: r.request_id }
            }
            "Network.webSocketFrameSent" | "Network.webSocketFrameReceived" => {
                let f: SocketFrame = serde_json::from_value(params)?;
                Crossing::Frame {
                    bytes: payload_bytes(f.response.opcode, &f.response.payload_data),
                }
            }
            _ => return Ok(None),
        }))
    };
    read(&method).unwrap_or_else(|err| {
        tracing::warn!(method, error = %chain(&err), "a frame's network event was not read: what it told is not counted");
        None
    })
}

/// Hear `frame` until it goes, each crossing sent on `tell`.
async fn hear(browser: Browser, frame: TargetId, tell: mpsc::UnboundedSender<Crossing>) {
    if let Err(err) = try_hear(&browser, &frame, &tell).await {
        tracing::warn!(error = %chain(&err), "a cross-site frame's traffic is not heard");
    }
}

async fn try_hear(
    browser: &Browser,
    frame: &TargetId,
    tell: &mpsc::UnboundedSender<Crossing>,
) -> Result<()> {
    let cdp = browser.cdp();
    // Listening before anything is sent: no event can come first.
    let mut messages = cdp
        .event_listener::<EventReceivedMessageFromTarget>()
        .await?;
    let mut detached = cdp.event_listener::<EventDetachedFromTarget>().await?;
    let mut destroyed = cdp.event_listener::<EventTargetDestroyed>().await?;
    let attach = AttachToTargetParams::builder()
        .target_id(frame.clone())
        .flatten(false)
        .build()
        .map_err(Error::Other)?;
    let session = browser.call(attach).await?.session_id;
    browser
        .call(SendMessageToTarget {
            message: ENABLE_NETWORK.to_string(),
            session_id: session.inner().clone(),
        })
        .await?;
    loop {
        tokio::select! {
            Some(message) = messages.next() => {
                if message.session_id != session {
                    continue;
                }
                if let Some(crossing) = crossing_of(&message.message)
                    && tell.send(crossing).is_err()
                {
                    // No one hears the page any more.
                    return Ok(());
                }
            }
            Some(gone) = detached.next() => {
                if gone.session_id == session {
                    return Ok(());
                }
            }
            Some(gone) = destroyed.next() => {
                if gone.target_id == *frame {
                    return Ok(());
                }
            }
            else => return Ok(()),
        }
    }
}

/// What crosses for `page` from now on.
pub(crate) async fn crossings(page: &chromey::Page, browser: &Browser) -> Result<Crossings> {
    let own = PageCrossings {
        sent: page.event_listener().await?,
        chunks: page.event_listener().await?,
        finished: page.event_listener().await?,
        failed: page.event_listener().await?,
        frames_sent: page.event_listener().await?,
        frames_received: page.event_listener().await?,
    };
    let mut attached = page.event_listener::<EventAttachedToTarget>().await?;
    let (tell, heard) = mpsc::unbounded_channel();
    let browser = browser.clone();
    let watch = tokio::spawn(async move {
        // Dropped with the watch, which stops hearing the frames with it.
        let mut hearing = JoinSet::new();
        loop {
            tokio::select! {
                event = attached.next() => {
                    let Some(event) = event else { break };
                    if event.target_info.r#type == "iframe" {
                        hearing.spawn(hear(browser.clone(), event.target_info.target_id.clone(), tell.clone()));
                    }
                }
                Some(_) = hearing.join_next() => {}
            }
        }
        while hearing.join_next().await.is_some() {}
    });
    let watch = AbortOnDrop(watch);
    let frames = futures::stream::unfold((heard, watch), |(mut heard, watch)| async move {
        let crossing = heard.recv().await?;
        Some((crossing, (heard, watch)))
    });
    Ok(futures::stream::select(own, frames).boxed())
}

#[cfg(test)]
#[path = "../../tests/unit/page/traffic.rs"]
mod tests;
