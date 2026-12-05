//! A live page's requests as every tool tells them, and the engine's say over them.

use crate::judge::RequestKind;
use async_trait::async_trait;
use bytes::Bytes;
use futures::future::BoxFuture;
use http::HeaderMap;

/// Reads the body of a reply the page was served, when it is asked for.
pub(crate) type ReadBody = Box<dyn Fn() -> BoxFuture<'static, Result<Bytes, String>> + Send + Sync>;

/// Reads the cookies the tool sends with the request's address now (each its name and value), when
/// it is asked for.
pub(crate) type ReadCookies =
    Box<dyn Fn() -> BoxFuture<'static, Option<Vec<(String, String)>>> + Send + Sync>;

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
    /// Its address does not parse: what it is cannot be told.
    Unparsable,
}

/// A reply the engine gives in the network's place: `200`, with these headers and this body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    pub headers: HeaderMap,
    pub body: Bytes,
}

/// What the tool does with a request it asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Send,
    /// Never answered while the page shows the document that asked.
    Hold,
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
