//! Finds an element wherever the page draws it.

use std::collections::HashMap;

use async_trait::async_trait;
use chromey::Command;
use chromey::cdp::browser_protocol::dom::{
    EventAttributeModified, EventChildNodeCountUpdated, EventChildNodeInserted,
    EventChildNodeRemoved, EventDocumentUpdated, EventShadowRootPushed, GetBoxModelParams,
    GetContentQuadsParams, GetDocumentParams, Node, NodeId, Quad, QuerySelectorAllParams,
};
use chromey::cdp::browser_protocol::page::{EventFrameStoppedLoading, FrameId};
use chromey::cdp::browser_protocol::target::{
    AttachToTargetParams, DetachFromTargetParams, EventAttachedToTarget,
    EventReceivedMessageFromTarget, SessionId, TargetId,
};
use chromey::listeners::EventStream;
use futures::stream::{BoxStream, SelectAll};
use futures::{Stream, StreamExt};
use serde::Deserialize;
use tokio::time::Instant;

use super::Page;
use super::frames::SendMessageToTarget;
use super::input::ElementBox;
use super::session::{PageSession, Session};
use crate::browser::Browser;
use crate::error::{Error, Result, chain};

/// Where `DOM` commands go: the page's own session, or a cross-site frame's.
#[async_trait]
trait Dom: Send {
    async fn run<C>(&mut self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send;
}

struct Own<'a>(&'a PageSession);

#[async_trait]
impl Dom for Own<'_> {
    async fn run<C>(&mut self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send,
    {
        self.0.call(cmd).await
    }
}

/// A cross-site frame's session.
struct Remote<'a> {
    browser: &'a Browser,
    session: &'a SessionId,
    messages: &'a mut EventStream<EventReceivedMessageFromTarget>,
    frames: &'a mut Frames,
    until: Instant,
}

#[async_trait]
impl Dom for Remote<'_> {
    async fn run<C>(&mut self, cmd: C) -> Result<C::Response>
    where
        C: Command + Send + 'static,
        C::Response: Send,
    {
        self.frames.next += 1;
        let id = self.frames.next;
        let message = serde_json::json!({ "id": id, "method": cmd.identifier(), "params": cmd });
        self.browser
            .call(SendMessageToTarget {
                message: message.to_string(),
                session_id: self.session.inner().clone(),
            })
            .await?;
        let (messages, frames) = (&mut *self.messages, &mut *self.frames);
        let (session, until) = (self.session, self.until);
        let answer = async {
            while let Some(m) = messages.next().await {
                let Ok(answer) = serde_json::from_str::<Answer>(&m.message) else {
                    continue;
                };
                match answer.id {
                    None => frames.note(&m.session_id),
                    Some(n) if n == id && m.session_id == *session => {
                        return match answer.error {
                            Some(error) => Err(Error::refused(serde_json::from_value(error)?)),
                            None => Ok(C::response_from_value(answer.result)?),
                        };
                    }
                    Some(_) => {}
                }
            }
            Err(Error::Message("the browser's events ended".into()))
        };
        tokio::time::timeout_at(until, answer)
            .await
            .map_err(|_| Error::Message("the frame did not answer in time".into()))?
    }
}

/// A message of a frame's session: an answer has an id, an event none.
#[derive(Deserialize)]
struct Answer {
    id: Option<u64>,
    #[serde(default)]
    result: serde_json::Value,
    error: Option<serde_json::Value>,
}

/// The trees of a document: its own, its shadow roots' and its same-process frames' documents, and
/// the owners of its cross-site frames.
#[derive(Debug, Default, PartialEq)]
struct Trees {
    roots: Vec<NodeId>,
    elsewhere: Vec<(FrameId, NodeId)>,
}

impl Trees {
    fn of(document: &Node) -> Trees {
        let mut trees = Trees {
            roots: vec![document.node_id],
            elsewhere: Vec::new(),
        };
        let mut stack = vec![document];
        while let Some(node) = stack.pop() {
            for root in node.shadow_roots.iter().flatten() {
                trees.roots.push(root.node_id);
                stack.push(root);
            }
            match (&node.content_document, &node.frame_id) {
                (Some(inner), _) => {
                    trees.roots.push(inner.node_id);
                    stack.push(inner);
                }
                (None, Some(frame)) if matches!(node.local_name.as_str(), "iframe" | "frame") => {
                    trees.elsewhere.push((frame.clone(), node.node_id));
                }
                _ => {}
            }
            stack.extend(node.children.iter().flatten().rev());
        }
        trees
    }
}

/// The box a quad encloses, when it has an area.
fn drawn(quad: &Quad) -> Option<ElementBox> {
    let points = quad.inner();
    if points.len() != 8 {
        return None;
    }
    let xs = [points[0], points[2], points[4], points[6]];
    let ys = [points[1], points[3], points[5], points[7]];
    let (left, right) = (
        xs.iter().copied().fold(f64::MAX, f64::min),
        xs.iter().copied().fold(f64::MIN, f64::max),
    );
    let (top, bottom) = (
        ys.iter().copied().fold(f64::MAX, f64::min),
        ys.iter().copied().fold(f64::MIN, f64::max),
    );
    let (width, height) = (right - left, bottom - top);
    (width > 0.0 && height > 0.0).then_some(ElementBox {
        x: left + width / 2.0,
        y: top + height / 2.0,
        width,
        height,
    })
}

/// What a look's command came to.
fn shown<T>(answer: Result<T>, trouble: &mut Option<Error>) -> Option<T> {
    match answer {
        Ok(answer) => Some(answer),
        Err(Error::Gone(_) | Error::Element(_)) => None,
        Err(err) => {
            *trouble = Some(err);
            None
        }
    }
}

/// The first element of the document `dom` holds that `selector` matches and that has a box drawn,
/// and the document's cross-site frames.
async fn look_in(
    dom: &mut impl Dom,
    selector: &str,
    trouble: &mut Option<Error>,
) -> Result<(Option<ElementBox>, Trees)> {
    let document = dom
        .run(GetDocumentParams {
            depth: Some(-1),
            pierce: Some(true),
        })
        .await?
        .root;
    let trees = Trees::of(&document);
    for (n, root) in trees.roots.iter().enumerate() {
        let matched = match dom.run(QuerySelectorAllParams::new(*root, selector)).await {
            Err(err @ Error::Refused { .. }) if n == 0 => {
                return Err(Error::Script(format!("{selector:?} is no selector: {err}")));
            }
            answer => match shown(answer, trouble) {
                Some(matched) => matched.node_ids,
                None => continue,
            },
        };
        for node in matched {
            let quads = dom
                .run(GetContentQuadsParams {
                    node_id: Some(node),
                    ..Default::default()
                })
                .await;
            if let Some(found) = shown(quads, trouble).and_then(|q| q.quads.iter().find_map(drawn))
            {
                return Ok((Some(found), trees));
            }
        }
    }
    Ok((None, trees))
}

/// The page's changes `find` wakes on.
type Changes = SelectAll<BoxStream<'static, ()>>;

fn change<S, T>(events: S) -> BoxStream<'static, ()>
where
    S: Stream<Item = T> + Send + 'static,
{
    events.map(|_| ()).boxed()
}

impl Page {
    /// The box, in the viewport's CSS pixels, of the first element `selector` matches that is
    /// drawn, wherever the page draws it (see the module).
    ///
    /// # Errors
    /// [`Error::Element`] when none was drawn by `until`, or the failure of a command of the last
    /// look.
    pub async fn find(&self, selector: &str, until: Instant) -> Result<ElementBox> {
        let page = &self.session.page;
        let mut changes: Changes = futures::stream::select_all([
            change(page.event_listener::<EventChildNodeInserted>().await?),
            change(page.event_listener::<EventChildNodeRemoved>().await?),
            change(page.event_listener::<EventChildNodeCountUpdated>().await?),
            change(page.event_listener::<EventAttributeModified>().await?),
            change(page.event_listener::<EventShadowRootPushed>().await?),
            change(page.event_listener::<EventDocumentUpdated>().await?),
            change(page.event_listener::<EventFrameStoppedLoading>().await?),
            change(page.event_listener::<EventAttachedToTarget>().await?),
        ]);
        let browser = &self.session.browser;
        let mut messages = browser
            .cdp()
            .event_listener::<EventReceivedMessageFromTarget>()
            .await?;
        let mut frames = Frames::default();
        let found = loop {
            let mut trouble = None;
            match self
                .look(selector, &mut frames, &mut messages, until, &mut trouble)
                .await
            {
                Ok(Some(found)) => break Ok(found),
                Ok(None) => {}
                Err(err) => break Err(err),
            }
            let woke =
                tokio::time::timeout_at(until, frames.next_change(&mut changes, &mut messages))
                    .await;
            if woke.is_err() {
                break Err(trouble.unwrap_or_else(|| {
                    Error::Element(format!("nothing {selector:?} matches was drawn"))
                }));
            }
        };
        frames.detach(browser).await;
        found
    }

    /// One look: the page's own document, then each cross-site frame's, its box moved by where its
    /// frame's content is drawn.
    async fn look(
        &self,
        selector: &str,
        frames: &mut Frames,
        messages: &mut EventStream<EventReceivedMessageFromTarget>,
        until: Instant,
        trouble: &mut Option<Error>,
    ) -> Result<Option<ElementBox>> {
        let (found, trees) = look_in(&mut Own(&self.session), selector, trouble).await?;
        if found.is_some() {
            return Ok(found);
        }
        let browser = &self.session.browser;
        for (frame, owner) in trees.elsewhere {
            let measured = self
                .session
                .call(GetBoxModelParams {
                    node_id: Some(owner),
                    ..Default::default()
                })
                .await;
            let Some(owner) = shown(measured, trouble) else {
                continue;
            };
            let Some(session) = shown(frames.session(browser, &frame).await, trouble).flatten()
            else {
                continue;
            };
            let mut dom = Remote {
                browser,
                session: &session,
                messages: &mut *messages,
                frames: &mut *frames,
                until,
            };
            match look_in(&mut dom, selector, trouble).await {
                Ok((Some(found), _)) => {
                    let at = owner.model.content.inner();
                    return Ok(Some(ElementBox {
                        x: found.x + at[0],
                        y: found.y + at[1],
                        ..found
                    }));
                }
                Ok((None, _)) => {}
                // The frame's session is made again next time.
                Err(err) => {
                    frames.forget(&frame);
                    if !matches!(err, Error::Gone(_)) {
                        *trouble = Some(err);
                    }
                }
            }
        }
        Ok(None)
    }
}

/// The cross-site frames' sessions a `find` made, kept until it ends: their events are changes too.
#[derive(Default)]
struct Frames {
    sessions: HashMap<FrameId, SessionId>,
    next: u64,
    /// One of their events came while a look waited for an answer.
    missed: bool,
}

impl Frames {
    /// The session of `frame`'s target, attached once; none when the frame has no target of its
    /// own.
    async fn session(&mut self, browser: &Browser, frame: &FrameId) -> Result<Option<SessionId>> {
        if let Some(session) = self.sessions.get(frame) {
            return Ok(Some(session.clone()));
        }
        let attach = AttachToTargetParams::builder()
            .target_id(TargetId::new(frame.inner().clone()))
            .flatten(false)
            .build()
            .map_err(Error::Other)?;
        let session = match browser.call(attach).await {
            Ok(attached) => attached.session_id,
            Err(Error::Gone(_)) => return Ok(None),
            Err(err) => return Err(err),
        };
        self.sessions.insert(frame.clone(), session.clone());
        Ok(Some(session))
    }

    fn forget(&mut self, frame: &FrameId) {
        self.sessions.remove(frame);
    }

    /// An event of `session` was read while a look waited for an answer.
    fn note(&mut self, session: &SessionId) {
        self.missed |= self.sessions.values().any(|s| s == session);
    }

    /// The next change of the page or of one of these frames, at once when one of theirs came
    /// during the last look.
    async fn next_change(
        &mut self,
        changes: &mut Changes,
        messages: &mut EventStream<EventReceivedMessageFromTarget>,
    ) {
        if std::mem::take(&mut self.missed) {
            return;
        }
        loop {
            tokio::select! {
                Some(()) = changes.next() => return,
                Some(m) = messages.next() => {
                    let event = serde_json::from_str::<Answer>(&m.message).is_ok_and(|a| a.id.is_none());
                    if event && self.sessions.values().any(|s| *s == m.session_id) {
                        return;
                    }
                }
                else => return std::future::pending().await,
            }
        }
    }

    async fn detach(self, browser: &Browser) {
        for session in self.sessions.into_values() {
            if let Err(err) = browser
                .call(DetachFromTargetParams {
                    session_id: Some(session),
                })
                .await
            {
                tracing::warn!(error = %chain(&err), "a frame's session was not detached");
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/find.rs"]
mod tests;
