//! The relay's one debug line for each request it handles, written once as the request leaves.
//!
//! It carries no credential and not the exit's address: addresses are masked and errors written
//! without the exit ([`nr_shared::mask`]).

use http::Method;
use nr_shared::mask::{mask_text, without_proxy_address};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::engine::requests::Refused;
use crate::judge::RequestKind;

/// How many characters of an address the line writes.
const ADDRESS_CHARACTERS: usize = 120;

/// What the relay did with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Did {
    /// Nothing: it came once the render was over, or names no web address.
    Nothing,
    /// Answered with the document the session already fetched.
    Fetched,
    /// Refused unsent, by the request policy.
    Refused(Refused),
    /// Held unanswered while the render lasts and nothing let it go: a list's next part no act let
    /// go, or a request asked while the page was read that did not go on with the page.
    Held,
    /// Held (a list's next part, or a request asked while the page was read), then let go and sent
    /// through the step's session.
    Released,
    /// Answered in the network's place, nothing sent: from the resource store, or a style sheet the
    /// document already loaded given again.
    Given,
    /// Sent through the step's session.
    Sent,
}

impl Did {
    fn word(self) -> &'static str {
        match self {
            Self::Nothing => "nothing",
            Self::Fetched => "the document fetched",
            Self::Refused(Refused::Unread) => "refused, unread",
            Self::Refused(Refused::Blocked) => "blocked",
            Self::Refused(Refused::Media) => "failed as media",
            Self::Refused(Refused::Vendor) => "kept out, a vendor's",
            Self::Refused(Refused::OtherSite) => "refused, another site's",
            Self::Refused(Refused::Unparsable) => "refused, unparsable",
            Self::Held => "held",
            Self::Released => "held, then sent",
            Self::Given => "given, not sent",
            Self::Sent => "sent",
        }
    }
}

/// One request the relay handles, written as it is dropped.
pub(super) struct Handled<'a> {
    started: Instant,
    /// The render's end: a request dropped unanswered after it was dropped with the render, else
    /// the renderer gave it up.
    stop: &'a CancellationToken,
    /// The step's exit, kept out of what is written.
    exit: Option<&'a str>,
    method: Method,
    address: String,
    /// As the engine is told it.
    id: Option<String>,
    kind: Option<RequestKind>,
    did: Did,
    /// When the session's reply's head came, from the start.
    head_ms: Option<u64>,
    status: Option<u16>,
    bytes: Option<usize>,
    /// How it ended, once it did.
    ended: Option<&'static str>,
    /// What failed it, with its causes.
    err: Option<String>,
}

impl<'a> Handled<'a> {
    /// A request asking `method` of `address`, come now, to a render that ends with `stop`, going
    /// out through `exit`.
    pub(super) fn new(
        method: &Method,
        address: &str,
        stop: &'a CancellationToken,
        exit: Option<&'a str>,
    ) -> Self {
        Self {
            started: Instant::now(),
            stop,
            exit,
            method: method.clone(),
            address: address.to_string(),
            id: None,
            kind: None,
            did: Did::Nothing,
            head_ms: None,
            status: None,
            bytes: None,
            ended: None,
            err: None,
        }
    }

    /// It is told as `kind`.
    pub(super) fn kind(&mut self, kind: RequestKind) {
        self.kind = Some(kind);
    }

    /// The engine is told of it as request `id`.
    pub(super) fn id(&mut self, id: &str) {
        self.id = Some(id.to_string());
    }

    /// The relay did so with it.
    pub(super) fn did(&mut self, did: Did) {
        self.did = did;
    }

    /// The session's reply's head came at `at`.
    pub(super) fn head(&mut self, at: Instant) {
        self.head_ms = Some(at.saturating_duration_since(self.started).as_millis() as u64);
    }

    /// Answered `status` with `bytes` of body, ended so.
    pub(super) fn answered(&mut self, status: u16, bytes: usize, ended: &'static str) {
        self.status = Some(status);
        self.bytes = Some(bytes);
        self.ended = Some(ended);
    }

    /// Ended so, the page answered `status`, failed by `err` (shown with its causes) when an error
    /// failed it.
    pub(super) fn failed(&mut self, status: u16, ended: &'static str, err: Option<String>) {
        self.status = Some(status);
        self.ended = Some(ended);
        self.err = err;
    }

    /// `text` without a credential or the exit's address.
    fn masked(&self, text: &str) -> String {
        let text = mask_text(text);
        match self.exit {
            Some(exit) => without_proxy_address(&text, exit),
            None => text,
        }
    }
}

/// `address` cut at [`ADDRESS_CHARACTERS`], `…` marking the cut.
fn cut(mut address: String) -> String {
    if let Some((at, _)) = address.char_indices().nth(ADDRESS_CHARACTERS) {
        address.truncate(at);
        address.push('…');
    }
    address
}

impl Drop for Handled<'_> {
    fn drop(&mut self) {
        let ended = self.ended.unwrap_or(if self.stop.is_cancelled() {
            "render over"
        } else {
            "given up by the renderer"
        });
        tracing::debug!(
            id = self.id.as_deref(),
            kind = self.kind.map(tracing::field::debug),
            method = %self.method,
            url = cut(self.masked(&self.address)),
            did = self.did.word(),
            status = self.status,
            bytes = self.bytes,
            head_ms = self.head_ms,
            ms = self.started.elapsed().as_millis() as u64,
            ended,
            error = self.err.as_deref().map(|err| self.masked(err)),
            "page request"
        );
    }
}
