//! A page that is live in a tool that runs it (a browser, a renderer), as the engines watch it
//! load.

use async_trait::async_trait;
use bytes::Bytes;
use futures::stream::BoxStream;
use http::HeaderMap;
use tokio::time::Instant;

use crate::judge::{Listing, RequestKind};

use crate::interfaces::ScrapeError;
use crate::judge::Ended;

/// Something that happened in a live page, as it happened.
#[derive(Debug, Clone)]
pub enum PageEvent {
    /// The page (any of its frames) sent a request.
    RequestSent {
        /// The tool's name for the request: its later events name it so.
        id: String,
        /// The address it was sent to.
        url: String,
        /// What it is for.
        kind: RequestKind,
        /// Its headers as sent, as far as the tool tells them.
        headers: HeaderMap,
        /// The address of the document that sent it, when the tool tells.
        document: Option<String>,
        /// What the interception says of it ([`crate::judge::Interception`]): a rule, a list, a
        /// `media` item or an anti-bot vendor names it, or nothing does.
        listing: Listing,
    },
    /// A request of the page was redirected: answered `status` with `headers`.
    RequestRedirected {
        /// The request, as it was told sent.
        id: String,
        /// The redirect's HTTP status, when the tool told one.
        status: Option<u16>,
        /// The redirect's headers.
        headers: HeaderMap,
    },
    /// A request's reply began to bring its body: its first bytes came, after its head. Told once
    /// a request, before its end: what readiness tells a stream by
    /// ([`crate::judge::Activity::began`]).
    ReplyBegan {
        /// The request, as it was told sent.
        id: String,
        /// Its reply's HTTP status, when the tool told one.
        status: Option<u16>,
        /// Its reply's headers.
        headers: HeaderMap,
    },
    /// A request of the page ended: answered or failed, with what the tool tells of its reply.
    RequestEnded {
        /// The request, as it was told sent.
        id: String,
        /// How it ended, and what the tool tells of its reply.
        ended: Ended,
    },
    /// The engine held a request of the page (a list's next part).
    RequestHeld {
        /// The request, as it is told sent.
        id: String,
    },
    /// An act of the request's own actions began on the page ([`crate::actions::Acts`]).
    Acted,
    /// The engine let a request it held go: it is sent.
    RequestReleased {
        /// The request, as it is told sent.
        id: String,
    },
    /// The engine refused a request of the page that an interception item says leaves this standing
    /// on the page.
    LeftBehind {
        /// What is left standing: a CSS selector.
        selector: String,
    },
    /// The main frame's request for a document failed, whatever reply it got, as the tool tells it.
    DocumentFailed(DocumentFailure),
    /// The main frame set off to another document.
    NavigationStarted,
    /// The main frame's navigation ended without a new document.
    NavigationEnded,
    /// The main frame committed a new document at `url`; `error_page`.
    Committed {
        /// The document's address.
        url: String,
        /// Whether it is the browser's own error page.
        error_page: bool,
    },
    /// The main frame's document was parsed (DOMContentLoaded).
    DomContentLoaded,
    /// The main frame's load event.
    Loaded,
    /// A frame of the page (any but its main frame) stands at a document at `url`, as its tool
    /// tells it.
    FrameAt {
        /// The tool's id of the frame.
        frame: String,
        /// Its document's address.
        url: String,
    },
    /// A frame of the page went away.
    FrameGone {
        /// The tool's id of the frame.
        frame: String,
    },
}

/// A document the main frame asked for that failed, as the tool tells it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentFailure {
    /// The document's address (its last hop's, when redirected).
    pub url: String,
    /// The status of the reply it got; none when it got none.
    pub status: Option<u16>,
    /// Why it failed, as the tool says.
    pub error: String,
    /// The tool failed it for its reply alone, an error status with no body, which it does not
    /// show.
    pub bodyless: Option<HeaderMap>,
}

impl std::fmt::Display for DocumentFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.status {
            Some(status) => write!(f, "{}: answered {status}, {}", self.url, self.error),
            None => write!(f, "{}: no reply, {}", self.url, self.error),
        }
    }
}

impl std::error::Error for DocumentFailure {}

/// The page's events, from when they were asked for, in order.
pub type PageEvents = BoxStream<'static, PageEvent>;

/// The engines' way into a live page.
#[async_trait]
pub trait LivePage: Send + Sync {
    /// The page's events from now on (each call is a stream of its own).
    async fn events(&self) -> Result<PageEvents, ScrapeError>;

    /// Run `source` in the isolated world of each document the page's main frame loads from now on,
    /// before its own scripts.
    async fn add_world_script(&mut self, source: &str) -> Result<(), ScrapeError>;

    /// Evaluate `expression` in the isolated world of the main frame's current document, a returned
    /// promise awaited, the value by value.
    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError>;

    /// The body of the reply to the page's request `id` (as its events name it), for a tool that
    /// holds a reply's body after the request ended and did not tell it then ([`Ended::body`]).
    async fn reply_body(&self, _id: &str) -> Result<Bytes, ScrapeError> {
        Err(ScrapeError::engine(
            "reply body",
            "this tool hands over no reply's body",
        ))
    }

    /// The current document, serialized, and the value of `with` (an expression of the page's
    /// isolated world, as [`Self::evaluate`] takes one) evaluated in the same call.
    async fn html(&self, with: &str) -> Result<(Bytes, serde_json::Value), ScrapeError>;

    /// The current document, serialized as [`Self::html`] serializes it, with the frames the page
    /// shows read into it.
    async fn framed_html(&self, most: usize, until: Instant) -> Result<Option<Bytes>, ScrapeError>;

    /// The main frame's address; none before it has one.
    async fn url(&self) -> Result<Option<String>, ScrapeError>;

    /// How many documents the page's main frame committed since the page was opened, counting every
    /// commit the tool told of before its last answer.
    async fn documents(&self) -> u64;
}

/// Status and headers of the main document as its tool received them, and where it came from.
#[derive(Debug, Clone)]
pub struct DocumentResponse {
    /// Its HTTP status.
    pub status: u16,
    /// Its headers.
    pub headers: HeaderMap,
    /// The address it came from, after any redirects.
    pub url: String,
}
