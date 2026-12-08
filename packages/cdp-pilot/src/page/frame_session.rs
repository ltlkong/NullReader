//! A cross-site frame's own session: the frame runs in a process and a CDP target of its own,
//! reached over a second, non-flattened session (`Target.sendMessageToTarget`, deprecated in CDP).
//! Everything the package does in such a frame once it runs goes through [`FrameSession`] (what it
//! takes before it runs goes on the session it attached on, `super::frames`); the frames a page gets
//! as they attach are watched by [`each_frame`].

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chromey::Command;
use chromey::cdp::browser_protocol::page::FrameId;
use chromey::cdp::browser_protocol::target::{
    AttachToTargetParams, DetachFromTargetParams, EventAttachedToTarget, EventDetachedFromTarget,
    EventReceivedMessageFromTarget, EventTargetDestroyed, SessionId, TargetId,
};
use chromey::listeners::EventStream;
use chromey::types::MethodId;
use chromey::{Method, Page};
use futures::StreamExt;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};
use tokio::task::{JoinError, JoinSet};
use tokio::time::Instant;

use super::session::Session;
use crate::browser::Browser;
use crate::error::{Error, Result, chain};
use crate::helpers::AbortOnDrop;

/// `Target.sendMessageToTarget`: `message` is a whole CDP command, run on the target of
/// `session_id`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SendMessageToTarget {
    message: String,
    session_id: String,
}

#[derive(Debug, Deserialize)]
struct SendMessageToTargetReturns {}

impl Method for SendMessageToTarget {
    fn identifier(&self) -> MethodId {
        "Target.sendMessageToTarget".into()
    }
}

impl Command for SendMessageToTarget {
    type Response = SendMessageToTargetReturns;
}

/// The whole CDP message of the command `id`: `method` with `params`.
fn message(id: u64, method: &str, params: &serde_json::Value) -> String {
    serde_json::json!({ "id": id, "method": method, "params": params }).to_string()
}

/// A message of a frame's session as the browser carries it: an answer has an id, an event a
/// method.
#[derive(Deserialize)]
struct Message {
    id: Option<u64>,
    #[serde(default)]
    result: serde_json::Value,
    error: Option<serde_json::Value>,
    method: Option<String>,
    #[serde(default)]
    params: serde_json::Value,
}

/// An event a frame's session sent.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub(crate) struct FrameEvent {
    /// `Domain.event`.
    pub(crate) method: String,
    #[serde(default)]
    pub(crate) params: serde_json::Value,
}

/// What a message of a frame's session is.
#[derive(Debug, PartialEq)]
enum Read {
    /// The answer to the command `id`: its result, or the error the frame gave.
    Answer(
        u64,
        std::result::Result<serde_json::Value, serde_json::Value>,
    ),
    /// One of its events.
    Event(FrameEvent),
}

/// `message` read as the browser writes it, a lone surrogate's escape as U+FFFD (as chromey reads
/// every message, `chromey::conn::replace_lone_surrogates`); none for one that is no CDP message.
fn read(message: &str) -> Option<Read> {
    let message = chromey::conn::replace_lone_surrogates(message.as_bytes());
    let message: Message = match serde_json::from_slice(&message) {
        Ok(message) => message,
        Err(err) => {
            tracing::warn!(error = %chain(&err), "a frame's message is no CDP message");
            return None;
        }
    };
    match (message.id, message.method) {
        (Some(id), _) => Some(Read::Answer(
            id,
            message.error.map_or(Ok(message.result), Err),
        )),
        (None, Some(method)) => Some(Read::Event(FrameEvent {
            method,
            params: message.params,
        })),
        (None, None) => None,
    }
}

/// The target a frame of another process is.
pub(crate) fn target_of(frame: &FrameId) -> TargetId {
    TargetId::new(frame.inner().clone())
}

/// What the session's reader shares with those who send on it.
#[derive(Default)]
struct Shared {
    /// The commands sent, waiting for their answer.
    waiting:
        HashMap<u64, oneshot::Sender<std::result::Result<serde_json::Value, serde_json::Value>>>,
    /// Where its events go, once asked for.
    events: Option<mpsc::UnboundedSender<FrameEvent>>,
    /// The session or its target ended: nothing more comes.
    ended: bool,
}

impl Shared {
    fn take(&mut self, read: Read) {
        match read {
            Read::Answer(id, answer) => {
                if let Some(waiting) = self.waiting.remove(&id) {
                    let _ = waiting.send(answer);
                }
            }
            Read::Event(event) => {
                if let Some(events) = &self.events
                    && events.send(event).is_err()
                {
                    self.events = None;
                }
            }
        }
    }

    /// Nothing more comes: who waits for an answer is told so, and its events end.
    fn end(&mut self) {
        self.ended = true;
        self.waiting.clear();
        self.events = None;
    }
}

/// A cross-site frame's own session, attached until it is let go of ([`FrameSession::detach`], or
/// dropped) or its target goes.
pub(crate) struct FrameSession {
    browser: Browser,
    frame: FrameId,
    session: SessionId,
    /// The id of the last command sent.
    sent: AtomicU64,
    shared: Arc<Mutex<Shared>>,
    /// When its commands are given up, if ever.
    until: Option<Instant>,
    /// Let go of already.
    let_go: bool,
    _reader: AbortOnDrop<()>,
}

impl std::fmt::Debug for FrameSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameSession")
            .field("frame", &self.frame)
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

impl FrameSession {
    /// A session of `target`, a frame of another process.
    ///
    /// # Errors
    /// [`Error::Gone`] when there is no such target any more; what fails the attach otherwise.
    pub(crate) async fn attach(browser: &Browser, target: TargetId) -> Result<Self> {
        let cdp = browser.cdp();
        // Listening before it is attached: nothing it says can come first.
        let messages = cdp
            .event_listener::<EventReceivedMessageFromTarget>()
            .await?;
        let detached = cdp.event_listener::<EventDetachedFromTarget>().await?;
        let destroyed = cdp.event_listener::<EventTargetDestroyed>().await?;
        let attach = AttachToTargetParams::builder()
            .target_id(target.clone())
            .flatten(false)
            .build()
            .map_err(Error::Other)?;
        let session = browser.call(attach).await?.session_id;
        let shared = Arc::new(Mutex::new(Shared::default()));
        let reader = tokio::spawn(listen(
            Listeners {
                messages,
                detached,
                destroyed,
            },
            session.clone(),
            target.clone(),
            shared.clone(),
        ));
        Ok(Self {
            browser: browser.clone(),
            frame: FrameId::new(target.inner().clone()),
            session,
            sent: AtomicU64::new(0),
            shared,
            until: None,
            let_go: false,
            _reader: AbortOnDrop(reader),
        })
    }

    /// Its commands given up at `until`.
    pub(crate) fn until(mut self, until: Instant) -> Self {
        self.until = Some(until);
        self
    }

    /// The answer to `method` with `params`, as the frame sends it back.
    ///
    /// # Errors
    /// [`Error::Gone`] when the session or its target ends first; the frame's refusal
    /// ([`Error::refused`], a command it lacks noted by the browser); a timeout past `until`.
    pub(crate) async fn send(
        &self,
        method: &str,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value> {
        let id = self.sent.fetch_add(1, Ordering::Relaxed) + 1;
        let (tell, answer) = oneshot::channel();
        {
            let mut shared = self.shared.lock().expect("frame session lock");
            if shared.ended {
                return Err(ended());
            }
            shared.waiting.insert(id, tell);
        }
        let answered = async {
            self.browser
                .call(SendMessageToTarget {
                    message: message(id, method, params),
                    session_id: self.session.inner().clone(),
                })
                .await?;
            answer.await.map_err(|_| ended())
        };
        let answered = match self.until {
            Some(until) => tokio::time::timeout_at(until, answered)
                .await
                .unwrap_or_else(|_| Err(Error::Message("the frame did not answer in time".into()))),
            None => answered.await,
        };
        let answered = answered.inspect_err(|_| {
            self.shared
                .lock()
                .expect("frame session lock")
                .waiting
                .remove(&id);
        })?;
        answered.map_err(|error| match serde_json::from_value(error) {
            Ok(refusal) => self.browser.noted(method, Error::refused(refusal)),
            Err(err) => err.into(),
        })
    }

    /// The session or its target ended by itself.
    pub(crate) fn is_ended(&self) -> bool {
        self.shared.lock().expect("frame session lock").ended
    }

    /// Its events from now on, until the session or its target ends. Asked again, the earlier
    /// stream ends.
    pub(crate) fn events(&self) -> BoxStream<'static, FrameEvent> {
        let (tell, events) = mpsc::unbounded_channel();
        let mut shared = self.shared.lock().expect("frame session lock");
        if !shared.ended {
            shared.events = Some(tell);
        }
        futures::stream::unfold(events, |mut events| async move {
            let event = events.recv().await?;
            Some((event, events))
        })
        .boxed()
    }

    /// The session let go of.
    pub(crate) async fn detach(mut self) {
        if let Some(detach) = self.letting_go() {
            detach.await;
        }
    }

    /// Its detach, once, unless the session ended by itself.
    fn letting_go(&mut self) -> Option<impl Future<Output = ()> + Send + 'static> {
        if self.is_ended() || std::mem::replace(&mut self.let_go, true) {
            return None;
        }
        let (browser, session) = (self.browser.clone(), self.session.clone());
        Some(async move {
            let detach = DetachFromTargetParams {
                session_id: Some(session),
            };
            match browser.call(detach).await {
                Ok(_) | Err(Error::Gone(_)) => {}
                Err(err) => {
                    tracing::warn!(error = %chain(&err), "a frame's session was not detached");
                }
            }
        })
    }
}

impl Drop for FrameSession {
    fn drop(&mut self) {
        if let Some(detach) = self.letting_go()
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            runtime.spawn(detach);
        }
    }
}

#[async_trait]
impl Session for FrameSession {
    async fn call<C>(&self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send,
    {
        let method = cmd.identifier();
        let answer = self.send(&method, &serde_json::to_value(&cmd)?).await?;
        Ok(C::response_from_value(answer)?)
    }

    async fn main_frame(&self) -> Result<FrameId> {
        Ok(self.frame.clone())
    }
}

fn ended() -> Error {
    Error::Gone("the frame's session ended".into())
}

/// What the session's reader listens to.
struct Listeners {
    messages: EventStream<EventReceivedMessageFromTarget>,
    detached: EventStream<EventDetachedFromTarget>,
    destroyed: EventStream<EventTargetDestroyed>,
}

/// Read what `session` says until it or `target` ends.
async fn listen(
    mut on: Listeners,
    session: SessionId,
    target: TargetId,
    shared: Arc<Mutex<Shared>>,
) {
    loop {
        tokio::select! {
            Some(said) = on.messages.next() => {
                if said.session_id != session {
                    continue;
                }
                if let Some(read) = read(&said.message) {
                    shared.lock().expect("frame session lock").take(read);
                }
            }
            Some(gone) = on.detached.next() => {
                if gone.session_id == session {
                    break;
                }
            }
            Some(gone) = on.destroyed.next() => {
                if gone.target_id == target {
                    break;
                }
            }
            else => break,
        }
    }
    shared.lock().expect("frame session lock").end();
}

/// Each cross-site frame of `page` as it attaches from now on, given to `start` (what runs for it,
/// in a task of its own), and what that came to, to `done`, until the page's events end. Dropped,
/// the watch stops, and every frame's task with it.
pub(crate) async fn each_frame<T, F, R, D>(
    page: &Page,
    mut start: F,
    mut done: D,
) -> Result<AbortOnDrop<()>>
where
    T: Send + 'static,
    F: FnMut(TargetId) -> R + Send + 'static,
    R: Future<Output = T> + Send + 'static,
    D: FnMut(std::result::Result<T, JoinError>) + Send + 'static,
{
    let mut attached = page.event_listener::<EventAttachedToTarget>().await?;
    let watch = tokio::spawn(async move {
        let mut running = JoinSet::new();
        loop {
            tokio::select! {
                event = attached.next() => {
                    let Some(event) = event else { break };
                    if event.target_info.r#type == "iframe" {
                        running.spawn(start(event.target_info.target_id.clone()));
                    }
                }
                Some(finished) = running.join_next() => done(finished),
            }
        }
        while let Some(finished) = running.join_next().await {
            done(finished);
        }
    });
    Ok(AbortOnDrop(watch))
}

#[cfg(test)]
#[path = "../../tests/unit/page/frame_session.rs"]
mod tests;
