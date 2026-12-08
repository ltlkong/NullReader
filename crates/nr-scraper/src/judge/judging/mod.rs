//! The judge a scraper judges by, shared by its engine and its runtime.

mod address;
mod document;
mod eval;
mod hold;
mod judgement;

use std::sync::Arc;

use arc_swap::ArcSwap;
use bytes::Bytes;
use futures::Stream;
use http::HeaderMap;
use nr_shared::model::Failure;
use nr_shared::seed::Held as HeldSeed;
use nr_shared::site::UrlCleaner;
use nr_shared::time::Clock;

pub(crate) use self::address::{check_address, sent_home};
pub(crate) use self::document::Document;
pub(crate) use self::eval::{Eval, Replied, Slot, Tri, Unanswered};
pub use self::hold::Held;
pub(crate) use self::hold::hold;
pub use self::judgement::{Judgement, Judging, Look, Reply};
use crate::content::charset;
use crate::judge::compile::Compiled;
use crate::judge::facts::Measurements;
use crate::judge::inspect::Inspector;
use crate::judge::outcome::{self, Answer, Attempt, Unjudged};
use crate::judge::own::OwnRequest;
use crate::judge::page::Drawing;
use crate::judge::ready::{Activity, Runs};
use crate::judge::requests::{BlockLists, Interception, ListParts};
use crate::judge::seed::{DocumentKind, JudgeSeed};

/// How much of a document is read to judge it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// A document is held back (not passed on) at most this long while its judgement is not
    /// settled.
    pub hold_bytes: usize,
    /// The most of a document's markup inspected at all: the content of its scripts and style
    /// sheets and what a tag carries beyond its first KiB are not counted, as the texts window
    /// counts.
    pub inspect_max_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            hold_bytes: 512 * 1024,
            inspect_max_bytes: 2 * 1024 * 1024,
        }
    }
}

/// A document judged, as whoever judged it hands it on: a page is judged once.
#[derive(Debug)]
pub struct Judged {
    /// The start of the document, held while it was judged, and what it was judged.
    pub held: Held,
}

/// What a scraper judges replies and pages by, shared by its engine and its runtime.
#[derive(Clone)]
pub struct Judge {
    set: HeldSeed<JudgeSeed>,
    /// The filter lists the set's interception names, as compiled.
    lists: Arc<ArcSwap<BlockLists>>,
    limits: Limits,
    /// Tells tracking parameters in a page's addresses (the assembly's).
    cleaner: Arc<dyn UrlCleaner>,
    /// Where "now" is read (a reply's `Retry-After` date).
    clock: Clock,
}

impl std::fmt::Debug for Judge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Judge")
            .field("set", &self.set)
            .field("lists", &self.lists)
            .field("limits", &self.limits)
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}

impl Judge {
    /// A judge by the set `set` holds and no filter lists yet, reading `limits` of a document,
    /// telling tracking parameters by `cleaner` and dates by `clock`.
    pub fn new(
        set: HeldSeed<JudgeSeed>,
        limits: Limits,
        cleaner: Arc<dyn UrlCleaner>,
        clock: Clock,
    ) -> Self {
        Self {
            set,
            lists: Arc::new(ArcSwap::from_pointee(BlockLists::none())),
            limits,
            cleaner,
            clock,
        }
    }

    /// How much of a document it reads.
    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// The set now.
    pub fn set(&self) -> Arc<Compiled> {
        self.set.now()
    }

    /// Judge by `set` from now on; documents and pages being judged keep theirs.
    pub fn replace(&self, set: Compiled) {
        self.set.replace(set);
    }

    /// The filter lists as compiled now.
    pub fn block_lists(&self) -> Arc<BlockLists> {
        self.lists.load_full()
    }

    /// Block by `lists` from now on; pages under way keep theirs.
    pub fn replace_block_lists(&self, lists: BlockLists) {
        self.lists.store(Arc::new(lists));
    }

    /// An inspection of a document of `document`'s kind (`None`: no HTML) sent with `headers`.
    pub fn inspector(&self, document: Option<DocumentKind>, headers: &HeaderMap) -> Inspector {
        let charset = match document {
            Some(DocumentKind::Drawn) => Some("utf-8".to_string()),
            _ => charset(headers),
        };
        Inspector::new(
            &self.set(),
            document,
            charset.as_deref(),
            self.limits.inspect_max_bytes,
        )
    }

    /// The judging of the document `inspector` reads, in reply to `reply`, by the set now.
    pub fn reply(&self, reply: Reply<'_>, inspector: &Inspector) -> Judging {
        Judging::new(
            self.set(),
            reply,
            inspector.document(),
            self.clock.now_ms(),
            self.cleaner.clone(),
        )
    }

    /// Judge a document of `document`'s kind (`None`: no HTML) as it downloads, in reply to
    /// `reply`, by the set now.
    ///
    /// # Errors
    /// The body's own error `E`, when reading it fails.
    pub async fn hold<E: From<Unjudged>>(
        &self,
        reply: Reply<'_>,
        document: Option<DocumentKind>,
        body: &mut (impl Stream<Item = Result<Bytes, E>> + Unpin),
    ) -> Result<Judged, E> {
        let mut inspector = self.inspector(document, reply.headers);
        let mut judging = self.reply(reply, &inspector);
        let held = hold(body, &mut inspector, &mut judging, self.limits.hold_bytes).await?;
        Ok(Judged { held })
    }

    /// Judge a page a tool drew, all of it in `document`, in reply to `reply`, by the set now;
    /// `measured`.
    ///
    /// # Errors
    /// [`Unjudged`] when the page cannot be judged.
    pub async fn drawn(
        &self,
        reply: Reply<'_>,
        document: Bytes,
        measured: Option<Measurements>,
        own_requests: &[OwnRequest],
        drawing: Option<Drawing>,
    ) -> Result<Judged, Unjudged> {
        let mut inspector = self.inspector(Some(DocumentKind::Drawn), reply.headers);
        inspector.feed(&document);
        inspector.end();
        let mut judging = self.reply(reply, &inspector);
        if let Some(measured) = measured {
            judging = judging.measured(measured);
        }
        if !own_requests.is_empty() {
            judging = judging.own_requests(own_requests);
        }
        if let Some(drawing) = drawing {
            judging = judging.drawn(drawing);
        }
        let chunks = vec![document];
        let judgement = judging.conclude(&mut inspector, &chunks).await?;
        Ok(Judged {
            held: Held {
                chunks,
                ended: true,
                judgement,
            },
        })
    }

    /// What a live page's reply alone shows, in reply to `reply`, by the set now, with what was
    /// `measured` of the page: read as its document commits, before any of the document is
    /// ([`Judging::by_reply`]). A page is judged in full once it is read.
    ///
    /// # Errors
    /// [`Unjudged`] when a rule's address cannot be read.
    pub fn replied(
        &self,
        reply: Reply<'_>,
        measured: Measurements,
    ) -> Result<Option<Judgement>, Unjudged> {
        Judging::new(
            self.set(),
            reply,
            Some(DocumentKind::Drawn),
            self.clock.now_ms(),
            self.cleaner.clone(),
        )
        .measured(measured)
        .by_reply()
    }

    /// What a judged reply is to the step that made the attempt `at`.
    ///
    /// # Errors
    /// The [`Failure`] the reply is to the step, with its reason and whom it blames.
    pub fn outcome(&self, replied: outcome::Replied<'_>, at: Attempt) -> Result<Answer, Failure> {
        outcome::reply(&self.set().lists, replied, at)
    }

    /// Whether a reply with `headers` was written by a proxy, not the origin.
    pub fn proxy_wrote(&self, headers: &HeaderMap) -> bool {
        outcome::is_proxy_generated(&self.set().lists, headers)
    }

    /// What tells a live page's request for a list's next part, by the set now (one per page).
    pub fn list_parts(&self) -> ListParts {
        ListParts::new(self.set().activity.clone())
    }

    /// What a live page's requests are to the interception, by the set and the lists now (one per
    /// page).
    pub fn interception(&self) -> Interception {
        let set = self.set();
        Interception::new(&set.intercept, &self.block_lists(), set.vendors.clone())
    }

    /// The activity of a live page `runs` runs, by the set now (one per page).
    pub fn activity(&self, runs: Runs) -> Activity {
        let set = self.set();
        Activity::new(
            set.activity(),
            set.intercept.own_sites(),
            runs,
            set.reads_own_bodies(),
        )
    }

    /// What the in-page probe is called with, by the set now.
    pub fn probe(&self) -> Arc<crate::judge::compile::Probe> {
        self.set().probe()
    }
}
