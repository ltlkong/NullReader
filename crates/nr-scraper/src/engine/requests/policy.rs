//! A live page's requests as every tool tells them, and the engine's say over them.

pub(crate) use crate::judge::ReadBody;
use crate::judge::RequestKind;
use async_trait::async_trait;
use bytes::Bytes;
use futures::future::BoxFuture;
use http::HeaderMap;
use nr_shared::time::Clock;
use std::sync::{Arc, OnceLock};
use tokio::sync::watch;

/// Reads the cookies the tool sends with the request's address now (each its name and value), when
/// it is asked for.
pub(crate) type ReadCookies =
    Box<dyn Fn() -> BoxFuture<'static, Option<Vec<(String, String)>>> + Send + Sync>;

/// How the body of the reply `reply` holds once it came is read: not yet until then.
pub(crate) fn reply_body(reply: &Arc<OnceLock<Bytes>>) -> ReadBody {
    let reply = reply.clone();
    Box::new(move || {
        let reply = reply.clone();
        Box::pin(async move {
            reply
                .get()
                .cloned()
                .ok_or_else(|| "no reply yet".to_string())
        })
    })
}

/// A request a page is about to send, as its tool tells it.
#[derive(Debug, Clone, Copy)]
pub struct Asked<'a> {
    /// As the page's events name it, when the tool tells.
    pub id: Option<&'a str>,
    pub method: &'a str,
    pub url: &'a str,
    pub kind: RequestKind,
    /// Asked by the page's main frame (for a document: the main frame's own), as far as the tool
    /// tells.
    pub main_frame: bool,
    /// Its headers as the page sent them.
    pub headers: &'a HeaderMap,
    /// Its body as the page sent it, when it carries one.
    pub body: Option<&'a [u8]>,
    /// The context the page runs in, by its id.
    pub context: &'a str,
}

/// A new id for a page's context, which its requests are asked by ([`Asked::context`]): a UUID v7
/// of the step's `clock`, made once as the context is, the same way on both engines.
pub(crate) fn context_id(clock: &Clock) -> String {
    clock.new_id().to_string()
}

/// Why a request is refused: nothing is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// Of a kind nothing reads, or the step leaves out.
    Unread,
    /// Blocked by the interception (an ad's, a tracker's, a chat widget's).
    Blocked,
    /// Named by a `media` item of the interception.
    Media,
    /// An anti-bot vendor's, kept out of a renderer.
    Vendor,
    /// To another site than its document's, on a page that sends only its own site's (a sister
    /// site's too) and its anti-bot vendors' requests: a page that loads the least.
    OtherSite,
    /// Its address does not parse: what it is cannot be told.
    Unparsable,
}

/// A reply the engine gives in the network's place: `200`, with these headers and this body, from
/// where it was kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub headers: HeaderMap,
    pub body: Bytes,
    pub from: GivenFrom,
}

/// Where a reply given in the network's place was kept, each counted apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GivenFrom {
    /// The resource store.
    Store,
    /// The page's memory: a style sheet its current document's load of it already brought.
    Memory,
}

/// A request held unsent until what holds it lets it go ([`Held::released`]): a list's next part
/// whose cursor came of a request sent in the act in force, until an act of the page's; on a
/// renderer's page, a request it asks while it is read, until it goes on (the light relay's).
pub struct Held {
    /// What lets it go, by number as each comes: the page's acts as they begin, or its goings on
    /// after its reads.
    lets_go: watch::Receiver<u64>,
    /// It goes once one after this one came.
    after: u64,
    /// What its going does, given the number of the one that let it go.
    goes: Box<dyn FnOnce(u64) + Send>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Held")
            .field("after", &self.after)
            .finish_non_exhaustive()
    }
}

/// Two are alike when they wait for the same one.
impl PartialEq for Held {
    fn eq(&self, other: &Self) -> bool {
        self.after == other.after
    }
}

impl Eq for Held {}

impl Held {
    /// Held until one after `after` comes of what `lets_go` counts (the page's acts, or its goings
    /// on), then `goes` with the number of that one.
    pub(crate) fn new(
        lets_go: watch::Receiver<u64>,
        after: u64,
        goes: Box<dyn FnOnce(u64) + Send>,
    ) -> Self {
        Self {
            lets_go,
            after,
            goes,
        }
    }

    /// Whether it is let go, once one after the one it waits to be past came: it is to be sent
    /// then. `false` once none can come any more (what lets it go is gone: the page's policy, or
    /// its relay): it is held for good.
    pub async fn released(mut self) -> bool {
        let after = self.after;
        let came = match self.lets_go.wait_for(|n| *n > after).await {
            Ok(n) => *n,
            Err(_) => return false,
        };
        (self.goes)(came);
        true
    }
}

/// What the tool does with a request it asked about.
#[derive(Debug, PartialEq, Eq)]
pub enum Decision {
    Send,
    /// Unsent until an act lets it go ([`Held::released`]), then sent; held for good, never
    /// answered while the page shows the document that asked, when none does.
    Hold(Held),
    Refuse(Refused),
    /// Answered with this reply, nothing sent; told as sent and ended as a request the page made.
    Serve(Served),
}

/// The engine's say over a live page's requests, given with a step.
#[async_trait]
pub trait RequestPolicy: Send + Sync + 'static {
    /// The kinds of request the tool asks about before it sends one; any other it sends unasked.
    fn asks(&self) -> &[RequestKind];

    /// What a request its tool named `named`, sent with `headers`, is.
    fn kind(&self, named: RequestKind, headers: &HeaderMap) -> RequestKind;

    /// What to do with `asked`.
    async fn decide(
        &self,
        asked: Asked<'_>,
        body: Option<ReadBody>,
        cookies: Option<ReadCookies>,
    ) -> Decision;

    /// The tool gave the page `served` ([`Decision::Serve`]) in the network's place.
    fn given(&self, served: &Served);

    /// The tool failed a request it paused to ask about, unasked.
    fn body_unread(&self);
}
