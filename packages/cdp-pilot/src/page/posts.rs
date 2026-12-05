//! POSTs the main frame's document sends to its own host, from the `Network` domain ([`Posts`]).

use std::collections::HashSet;

use chromey::cdp::browser_protocol::network::{
    EventLoadingFailed, EventLoadingFinished, EventRequestWillBeSent, LoaderId, ResourceType,
};
use chromey::cdp::browser_protocol::page::{EventFrameNavigated, Frame};
use chromey::listeners::EventStream;
use futures::StreamExt;
use tokio::sync::watch;

use crate::error::Result;
use crate::helpers::AbortOnDrop;

/// What the main frame's current document sent to its own host, as told so far.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PostsSent {
    /// The main frame's documents committed since the posts were followed.
    pub document: u64,
    /// The POSTs it sent to its own host.
    pub sent: u64,
    /// Of them, those on their way.
    pub open: u64,
}

/// The posts of the main frame's documents to their own host, followed from when they were asked
/// for ([`crate::Page::follow_posts`]; a document committed before is not followed), for as long as
/// this is kept.
pub struct Posts {
    told: watch::Receiver<PostsSent>,
    _reading: AbortOnDrop<()>,
}

impl std::fmt::Debug for Posts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Posts")
            .field("told", &*self.told.borrow())
            .finish_non_exhaustive()
    }
}

impl Posts {
    pub(crate) async fn follow(page: &chromey::Page) -> Result<Self> {
        let streams = Streams {
            navigated: page.event_listener().await?,
            sent: page.event_listener().await?,
            finished: page.event_listener().await?,
            failed: page.event_listener().await?,
        };
        let (tell, told) = watch::channel(PostsSent::default());
        let reading = AbortOnDrop(tokio::spawn(read(streams, tell)));
        Ok(Self {
            told,
            _reading: reading,
        })
    }

    /// What the current document sent, told anew at each change.
    pub fn told(&self) -> watch::Receiver<PostsSent> {
        self.told.clone()
    }
}

/// The page's events the posts are told from.
struct Streams {
    navigated: EventStream<EventFrameNavigated>,
    sent: EventStream<EventRequestWillBeSent>,
    finished: EventStream<EventLoadingFinished>,
    failed: EventStream<EventLoadingFailed>,
}

/// Read `streams` as the browser tells them into `tell`, until they end (the page's session is
/// gone).
async fn read(mut streams: Streams, tell: watch::Sender<PostsSent>) {
    let mut followed = Followed::default();
    loop {
        // Of events already received, the earlier kind first.
        let changed = tokio::select! {
            biased;
            Some(e) = streams.navigated.next() => followed.committed(&e.frame),
            Some(e) = streams.sent.next() => followed.sent(&e),
            Some(e) = streams.finished.next() => followed.ended(e.request_id.inner()),
            Some(e) = streams.failed.next() => followed.ended(e.request_id.inner()),
            else => return,
        };
        if changed {
            tell.send_replace(followed.told);
        }
    }
}

/// An address's host and port (as written: none for the scheme's own).
type Host = (String, Option<u16>);

fn host_of(url: &str) -> Option<Host> {
    let uri: http::Uri = url.parse().ok()?;
    let authority = uri.authority()?;
    Some((authority.host().to_string(), authority.port_u16()))
}

/// The main frame's current document, as followed.
#[derive(Debug, Default)]
struct Followed {
    /// What is told of it.
    told: PostsSent,
    /// Its loader, once a document committed.
    loader: Option<LoaderId>,
    /// The host it is on; none for a document on no host, which sends none to it.
    host: Option<Host>,
    /// Its posts on their way, by the browser's ids.
    open: HashSet<String>,
}

impl Followed {
    /// `frame` committed a document.
    fn committed(&mut self, frame: &Frame) -> bool {
        if frame.parent_id.is_some() {
            return false;
        }
        self.loader = Some(frame.loader_id.clone());
        self.host = host_of(&frame.url);
        self.open.clear();
        self.told = PostsSent {
            document: self.told.document + 1,
            sent: 0,
            open: 0,
        };
        true
    }

    /// A request was sent: one of the current document's POSTs to its own host, not a navigation,
    /// is on its way.
    fn sent(&mut self, e: &EventRequestWillBeSent) -> bool {
        let own = self.loader.as_ref() == Some(&e.loader_id)
            && e.request.method == "POST"
            && e.r#type != Some(ResourceType::Document)
            && self.host.is_some()
            && host_of(&e.request.url) == self.host;
        if !own || !self.open.insert(e.request_id.inner().clone()) {
            return false;
        }
        self.told.sent += 1;
        self.told.open += 1;
        true
    }

    /// Request `id` ended, answered or failed.
    fn ended(&mut self, id: &str) -> bool {
        if !self.open.remove(id) {
            return false;
        }
        self.told.open -= 1;
        true
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/posts.rs"]
mod tests;
