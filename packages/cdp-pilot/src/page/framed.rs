//! A page's document with its frames read into it ([`Page::html_with_frames`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use chromey::cdp::browser_protocol::dom::GetFrameOwnerParams;
use chromey::cdp::browser_protocol::page::{Frame, FrameId, FrameTree, GetFrameTreeParams};
use chromey::cdp::browser_protocol::target::{FilterEntry, GetTargetsParams, TargetFilter};
use chromey::cdp::js_protocol::runtime::ExecutionContextId;
use futures::FutureExt;
use futures::future::{BoxFuture, join_all};
use serde::Deserialize;
use tokio::time::Instant;

use super::Page;
use super::frame_session::{FrameSession, target_of};
use super::session::Session;
use super::world::{self, World};
use crate::browser::Browser;
use crate::error::{Error, Result, chain};

/// The serialization of a document around its frames' `<iframe>`s.
const SERIALIZE: &str = include_str!("framed.js");

/// The protocols of the frames read: a document of the web, and one the page made.
const READABLE: [&str; 5] = ["http", "https", "about", "blob", "data"];

/// A piece of a document's HTML as `framed.js` gives it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(untagged)]
enum Piece {
    /// The HTML as written.
    Text(String),
    /// Where an `<iframe>`'s `srcdoc` goes, in its start tag.
    Frame(usize, Option<String>),
}

/// A document as read, with the frames it holds.
#[derive(Debug, Clone, Default, PartialEq)]
struct Read {
    /// Its HTML, in pieces around the `<iframe>`s of the frames looked for.
    pieces: Vec<Piece>,
    /// The frames its pieces name, by their place: each one's document as read, none for one not
    /// read.
    frames: Vec<Option<Read>>,
}

/// Where a page's cross-site frames are, each a target of its own, and how each is reached.
#[async_trait]
trait CrossSite: Send + Sync {
    /// What a cross-site frame's commands go on.
    type Session: Session;

    /// The cross-site frames, by the frame that holds each.
    async fn held(&self) -> Result<HashMap<FrameId, Vec<FrameId>>>;

    /// A session of `frame`'s own.
    async fn attach(&self, frame: &FrameId) -> Result<Self::Session>;

    /// `session` let go of.
    async fn detach(&self, session: Self::Session);
}

#[async_trait]
impl CrossSite for Browser {
    type Session = FrameSession;

    /// Of every frame target the browser has (it tells no page's apart), by the frame that holds
    /// each.
    async fn held(&self) -> Result<HashMap<FrameId, Vec<FrameId>>> {
        let frames = GetTargetsParams::builder()
            .filter(TargetFilter::new(vec![FilterEntry {
                exclude: None,
                r#type: Some("iframe".into()),
            }]))
            .build();
        let mut held: HashMap<FrameId, Vec<FrameId>> = HashMap::new();
        for target in self.call(frames).await?.target_infos {
            if let Some(holder) = target.parent_frame_id {
                held.entry(holder)
                    .or_default()
                    .push(FrameId::new(target.target_id.inner().clone()));
            }
        }
        Ok(held)
    }

    async fn attach(&self, frame: &FrameId) -> Result<FrameSession> {
        FrameSession::attach(self, target_of(frame)).await
    }

    async fn detach(&self, session: FrameSession) {
        session.detach().await;
    }
}

impl Page {
    /// The main frame's document, serialized as [`Page::html_with`] reads it, with the frames it
    /// shows read into it (see the module).
    ///
    /// # Errors
    /// What fails reading the page's own document.
    pub async fn html_with_frames(&self, most: usize, until: Instant) -> Result<Option<String>> {
        with_frames(
            &self.world,
            &self.session,
            &self.session.browser,
            most,
            until,
        )
        .await
    }
}

/// [`Page::html_with_frames`] of the page `session` is, whose world is `world` and whose cross-site
/// frames `cross_site` reaches.
async fn with_frames<S: Session, C: CrossSite>(
    world: &World,
    session: &S,
    cross_site: &C,
    most: usize,
    until: Instant,
) -> Result<Option<String>> {
    let tree = session
        .call(GetFrameTreeParams::default())
        .await?
        .frame_tree;
    let elsewhere = cross_site.held().await?;
    let holds = tree.child_frames.as_ref().is_some_and(|c| !c.is_empty())
        || elsewhere.contains_key(&tree.frame.id);
    if !holds {
        return Ok(None);
    }
    let context = world.context(session).await?;
    let reading = Reading {
        world,
        cross_site,
        elsewhere: &elsewhere,
        until,
    };
    let read = reading.document(session, context, &tree, false).await?;
    Ok(Some(compose(&read, most)))
}

/// A frame a document holds: drawn in the document's own process, or in a process of its own (a
/// cross-site frame).
enum Held<'a> {
    Here(&'a FrameTree),
    Elsewhere(FrameId),
}

impl Held<'_> {
    fn id(&self) -> &FrameId {
        match self {
            Held::Here(node) => &node.frame.id,
            Held::Elsewhere(frame) => frame,
        }
    }
}

/// One reading of a page's document with its frames.
struct Reading<'a, C: CrossSite> {
    world: &'a World,
    cross_site: &'a C,
    /// The page's cross-site frames, by the frame that holds each.
    elsewhere: &'a HashMap<FrameId, Vec<FrameId>>,
    /// When a frame not read yet is not read.
    until: Instant,
}

impl<C: CrossSite> Reading<'_, C> {
    /// The document of `node`, in its world `context` on `at`, with the frames it holds read.
    async fn document<S: Session>(
        &self,
        at: &S,
        context: ExecutionContextId,
        node: &FrameTree,
        frame: bool,
    ) -> Result<Read> {
        let own = self.own(at, context, node, frame);
        let (pieces, marked) = if frame {
            within(self.until, own).await?
        } else {
            own.await?
        };
        let frames = join_all(marked.iter().map(|held| self.frame(at, held))).await;
        Ok(Read { pieces, frames })
    }

    /// The document's own HTML, around the elements of the frames it holds that were found in it.
    async fn own<'n, S: Session>(
        &self,
        at: &S,
        context: ExecutionContextId,
        node: &'n FrameTree,
        frame: bool,
    ) -> Result<(Vec<Piece>, Vec<Held<'n>>)> {
        let held = node
            .child_frames
            .iter()
            .flatten()
            .filter(|child| readable(&child.frame))
            .map(Held::Here)
            .chain(
                self.elsewhere
                    .get(&node.frame.id)
                    .into_iter()
                    .flatten()
                    .map(|frame| Held::Elsewhere(frame.clone())),
            );
        // A name of this document's own: its marks' in the world, and its elements' group.
        let name = key();
        let quoted = serde_json::to_string(&name)?;
        let mut marked = Vec::new();
        for held in held {
            let owner = match at.call(GetFrameOwnerParams::new(held.id().clone())).await {
                Ok(owner) => owner.backend_node_id,
                Err(err) => {
                    tracing::debug!(error = %chain(&err), "a frame's element was not found: it is not read");
                    continue;
                }
            };
            let mark = mark(&quoted, marked.len());
            match world::call_on(at, context, owner, &name, &mark).await {
                Ok(()) => marked.push(held),
                Err(err) => {
                    tracing::debug!(error = %chain(&err), "a frame's element was not marked: it is not read");
                }
            }
        }
        let expression = format!("({SERIALIZE})({quoted}, {frame})");
        let pieces = world::run_in::<_, Vec<Piece>>(at, context, &expression).await;
        if let Err(err) = world::release(at, &name).await {
            tracing::debug!(error = %chain(&err), "a document's frame elements were not let go");
        }
        Ok((pieces?, marked))
    }

    /// The document of the frame `held`, held by a document on `at`, as read; none when it is not
    /// read.
    fn frame<'r, S: Session>(
        &'r self,
        at: &'r S,
        held: &'r Held<'_>,
    ) -> BoxFuture<'r, Option<Read>> {
        async move {
            let read = match held {
                Held::Here(node) => self.here(at, node).await.map(Some),
                Held::Elsewhere(frame) => self.elsewhere(frame).await,
            };
            read.unwrap_or_else(|err| {
                tracing::debug!(error = %chain(&err), "a frame was not read: its iframe keeps the page's srcdoc");
                None
            })
        }
        .boxed()
    }

    /// A frame drawn in the process of the document that holds it, on the same session.
    async fn here<S: Session>(&self, at: &S, node: &FrameTree) -> Result<Read> {
        let context = within(self.until, self.world.frame(at, node.frame.id.clone())).await?;
        self.document(at, context, node, true).await
    }

    /// A cross-site frame, over a session of its own, let go of after.
    async fn elsewhere(&self, frame: &FrameId) -> Result<Option<Read>> {
        let session = within(self.until, self.cross_site.attach(frame)).await?;
        let read = self.attached(&session).await;
        self.cross_site.detach(session).await;
        read
    }

    async fn attached(&self, session: &C::Session) -> Result<Option<Read>> {
        let node = within(self.until, session.call(GetFrameTreeParams::default()))
            .await?
            .frame_tree;
        if !readable(&node.frame) {
            return Ok(None);
        }
        let context = within(self.until, self.world.frame(session, node.frame.id.clone())).await?;
        self.document(session, context, &node, true).await.map(Some)
    }
}

/// `read` answered by `until`, else not read.
async fn within<T>(until: Instant, read: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout_at(until, read)
        .await
        .map_err(|_| Error::Other("the frame did not answer in time".into()))?
}

/// A name no other document's reading uses.
fn key() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!("cdp-pilot-frames-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

/// The function run on a frame's element, with the element as `this`, in the world of the document
/// that holds it.
fn mark(quoted: &str, place: usize) -> String {
    format!(
        "function () {{ const owners = globalThis[{quoted}] || (globalThis[{quoted}] = new Map()); owners.set(this, {place}); }}"
    )
}

/// Whether `frame` holds a document that is read ([`READABLE`]).
fn readable(frame: &Frame) -> bool {
    frame.unreachable_url.is_none()
        && frame.url.split_once(':').is_some_and(|(scheme, _)| {
            READABLE
                .iter()
                .any(|readable| scheme.eq_ignore_ascii_case(readable))
        })
}

/// `read`'s HTML with each frame read written into its `<iframe>` as its `srcdoc`, the frames it
/// holds written into it first, in document order while the whole stays within `most` bytes.
fn compose(read: &Read, most: usize) -> String {
    let as_written = |srcdoc: Option<&str>| srcdoc.map_or_else(String::new, srcdoc_of);
    let mut size: usize = read
        .pieces
        .iter()
        .map(|piece| match piece {
            Piece::Text(text) => text.len(),
            Piece::Frame(_, srcdoc) => as_written(srcdoc.as_deref()).len(),
        })
        .sum();
    let mut html = String::with_capacity(size);
    for piece in &read.pieces {
        match piece {
            Piece::Text(text) => html.push_str(text),
            Piece::Frame(place, srcdoc) => {
                let own = as_written(srcdoc.as_deref());
                let room = most.saturating_sub(size - own.len());
                let framed = read
                    .frames
                    .get(*place)
                    .and_then(Option::as_ref)
                    .map(|frame| srcdoc_of(&compose(frame, room)))
                    .filter(|framed| framed.len() <= room);
                match framed {
                    Some(framed) => {
                        size = size - own.len() + framed.len();
                        html.push_str(&framed);
                    }
                    None => html.push_str(&own),
                }
            }
        }
    }
    html
}

/// ` srcdoc="…"`: `html` as an attribute's value, escaped as the HTML Standard escapes one.
fn srcdoc_of(html: &str) -> String {
    let mut written = String::with_capacity(html.len() + 10);
    written.push_str(" srcdoc=\"");
    for c in html.chars() {
        match c {
            '&' => written.push_str("&amp;"),
            '"' => written.push_str("&quot;"),
            '\u{a0}' => written.push_str("&nbsp;"),
            c => written.push(c),
        }
    }
    written.push('"');
    written
}

#[cfg(test)]
#[path = "../../tests/unit/page/framed.rs"]
mod tests;
