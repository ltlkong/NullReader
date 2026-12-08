//! What a parser is given: the document ([`Document`]) with its snapshots and style sheets, what
//! its task asks of its page ([`Asked`]), the sites' element traces ([`ElementTraces`]), and what
//! tells it to stop ([`Stop`]).

use std::collections::BTreeSet;
use std::sync::Arc;

use bytes::Bytes;
use nr_shared::element_traces::ElementTraceStore;
use nr_shared::model::{ContentKind, Format, Selectors, SiteKeys};
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::ParseError;
use crate::page::Pages;

/// The input file, whole.
#[derive(Debug, Clone)]
pub(crate) struct Document {
    /// Where the file came from (a page's final URL); base for resolving relative links. None for a
    /// file uploaded, which has no address.
    pub(crate) url: Option<Url>,
    /// The kind of file it is, as the scraper told its reply's.
    pub(crate) kind: ContentKind,
    /// The charset the file is written in, where known.
    pub(crate) charset: Option<String>,
    /// Formats this parser makes for the task: those requested that it outputs.
    pub(crate) formats: Vec<Format>,
    /// All of the file.
    pub(crate) body: Bytes,
    /// The snapshots the request's captures took of the page that its selectors name, each whole.
    pub(crate) snapshots: Vec<Snapshot>,
    /// The style sheets the page links to, each whole, in the page's order: read where a parser
    /// reads how the page looks, else none.
    pub(crate) sheets: Vec<Sheet>,
    /// The page side: the page parts of the parsers' seed and the notices the notice lists name
    /// ([`Pages::leaving_out`]).
    pub(crate) pages: Pages,
    /// What the task asks of its page beyond its formats: its address, its site and its selectors.
    pub(crate) asked: Arc<Asked>,
    /// What the sites keep of the elements selectors found.
    pub(crate) element_traces: ElementTraces,
    /// Told once nothing waits for the document any more: the converter stops there.
    pub(crate) stop: Stop,
}

/// A snapshot a request's capture took of the page.
#[derive(Debug, Clone)]
pub(crate) struct Snapshot {
    /// The capture's name.
    pub(crate) name: String,
    /// All of it.
    pub(crate) body: Bytes,
}

/// A style sheet the page links to.
#[derive(Debug, Clone)]
pub(crate) struct Sheet {
    /// Its address, absolute, as the page's link names it.
    pub(crate) url: String,
    /// All of it, as it came.
    pub(crate) body: Bytes,
}

/// What the task asks of its page beyond its formats, read from the task with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    /// The address the task fetches, normalized: the one its plan's template was matched to; none
    /// for a file uploaded, which has none.
    pub(crate) url: Option<String>,
    /// The site its plan was made for: its origin, and the template its address was matched to, if
    /// any; none for a task with no plan (a file uploaded).
    pub(crate) site: Option<SiteKeys>,
    /// The values the request reads off its page, by name: its selectors.
    pub(crate) selectors: Selectors,
    /// The captures its actions take in a loop, a snapshot a turn: a selector that reads one reads
    /// each, in turn order.
    pub(crate) looped: BTreeSet<String>,
}

/// What the sites keep of the elements selectors found ([`nr_shared::element_traces`]), and the
/// clock their time is read by.
#[derive(Clone)]
pub(crate) struct ElementTraces {
    /// Where they are kept.
    pub(crate) store: Arc<dyn ElementTraceStore>,
    /// What their time is read by.
    pub(crate) clock: Clock,
}

impl ElementTraces {
    /// The traces kept in `store`, their time read by `clock`.
    pub(crate) fn new(store: Arc<dyn ElementTraceStore>, clock: Clock) -> Self {
        Self { store, clock }
    }
}

impl std::fmt::Debug for ElementTraces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ElementTraces")
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

/// What tells a converter to stop: told once nothing waits for its document any more.
#[derive(Clone, Debug)]
pub(crate) struct Stop(CancellationToken);

impl Stop {
    /// Told when `token` is cancelled.
    pub(crate) fn new(token: CancellationToken) -> Self {
        Self(token)
    }

    /// Whether it is told.
    pub(crate) fn told(&self) -> bool {
        self.0.is_cancelled()
    }

    /// [`ParseError::Canceled`] once it is told.
    ///
    /// # Errors
    /// [`ParseError::Canceled`] once it is told: nothing waits for the document any more.
    pub(crate) fn check(&self) -> Result<(), ParseError> {
        if self.told() {
            Err(ParseError::Canceled)
        } else {
            Ok(())
        }
    }
}
