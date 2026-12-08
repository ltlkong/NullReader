//! Finds an element wherever the page draws it.

use std::collections::HashMap;

use chromey::cdp::browser_protocol::dom::{
    EventAttributeModified, EventChildNodeCountUpdated, EventChildNodeInserted,
    EventChildNodeRemoved, EventDocumentUpdated, EventShadowRootPushed, GetBoxModelParams,
    GetContentQuadsParams, GetDocumentParams, Node, NodeId, Quad, QuerySelectorAllParams,
};
use chromey::cdp::browser_protocol::page::{EventFrameStoppedLoading, FrameId};
use chromey::cdp::browser_protocol::target::EventAttachedToTarget;
use futures::stream::{BoxStream, SelectAll};
use futures::{FutureExt, Stream, StreamExt};
use tokio::time::Instant;

use super::Page;
use super::frame_session::{FrameSession, target_of};
use super::input::ElementBox;
use super::session::Session;
use crate::browser::Browser;
use crate::error::{Error, Result};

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
    dom: &impl Session,
    selector: &str,
    trouble: &mut Option<Error>,
) -> Result<(Option<ElementBox>, Trees)> {
    let document = dom
        .call(GetDocumentParams {
            depth: Some(-1),
            pierce: Some(true),
        })
        .await?
        .root;
    let trees = Trees::of(&document);
    for (n, root) in trees.roots.iter().enumerate() {
        let matched = match dom.call(QuerySelectorAllParams::new(*root, selector)).await {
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
                .call(GetContentQuadsParams {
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
        let mut frames = Frames::new(until);
        let found = loop {
            let mut trouble = None;
            frames.seen();
            match self.look(selector, &mut frames, &mut trouble).await {
                Ok(Some(found)) => break Ok(found),
                Ok(None) => {}
                Err(err) => break Err(err),
            }
            let woke = tokio::time::timeout_at(until, frames.next_change(&mut changes)).await;
            if woke.is_err() {
                break Err(trouble.unwrap_or_else(|| {
                    Error::Element(format!("nothing {selector:?} matches was drawn"))
                }));
            }
        };
        frames.detach().await;
        found
    }

    /// One look: the page's own document, then each cross-site frame's, its box moved by where its
    /// frame's content is drawn.
    async fn look(
        &self,
        selector: &str,
        frames: &mut Frames,
        trouble: &mut Option<Error>,
    ) -> Result<Option<ElementBox>> {
        let (found, trees) = look_in(&self.session, selector, trouble).await?;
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
            match look_in(session, selector, trouble).await {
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
struct Frames {
    sessions: HashMap<FrameId, FrameSession>,
    /// Their events, as they come.
    events: SelectAll<BoxStream<'static, ()>>,
    /// When their commands are given up.
    until: Instant,
}

impl Frames {
    fn new(until: Instant) -> Self {
        Self {
            sessions: HashMap::new(),
            events: SelectAll::new(),
            until,
        }
    }

    /// The session of `frame`'s target, attached once; none when the frame has no target of its
    /// own.
    async fn session(
        &mut self,
        browser: &Browser,
        frame: &FrameId,
    ) -> Result<Option<&FrameSession>> {
        if !self.sessions.contains_key(frame) {
            let session = match FrameSession::attach(browser, target_of(frame)).await {
                Ok(session) => session.until(self.until),
                Err(Error::Gone(_)) => return Ok(None),
                Err(err) => return Err(err),
            };
            self.events.push(change(session.events()));
            self.sessions.insert(frame.clone(), session);
        }
        Ok(self.sessions.get(frame))
    }

    fn forget(&mut self, frame: &FrameId) {
        self.sessions.remove(frame);
    }

    /// What they told until now is what the next look sees.
    fn seen(&mut self) {
        while let Some(Some(())) = self.events.next().now_or_never() {}
    }

    /// The next change of the page or of one of these frames: at once when one came during the last
    /// look.
    async fn next_change(&mut self, changes: &mut Changes) {
        tokio::select! {
            Some(()) = changes.next() => {}
            Some(()) = self.events.next() => {}
            else => std::future::pending().await,
        }
    }

    async fn detach(self) {
        for session in self.sessions.into_values() {
            session.detach().await;
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/find.rs"]
mod tests;
