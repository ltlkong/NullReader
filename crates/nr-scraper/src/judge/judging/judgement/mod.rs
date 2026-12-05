//! What a reply is, by the rules: every rule is tried over the response and the document's facts.

mod document;
mod eval;
mod hold;
mod own;
mod retry_after;
mod unjudged;

use std::sync::Arc;

use bytes::Bytes;
use http::HeaderMap;
use http::header::RETRY_AFTER;
use nr_shared::model::{Means, Verdict};
use nr_shared::site::UrlCleaner;

use self::document::Document;
pub(crate) use self::eval::{Eval, Replied, Slot, Tri};
pub use self::hold::Held;
pub(crate) use self::hold::hold;
use self::retry_after::retry_after_ms;
pub use self::unjudged::Unjudged;
use crate::judge::compile::{Compiled, Ready};
use crate::judge::facts::{Measurements, OwnRequest, cookie_names};
use crate::judge::inspect::{Collected, Facts, Inspector};
use crate::judge::page::{Drawing, Reading};
use crate::judge::reply::{check_address, sent_home, way_back};
use crate::judge::seed::{Check, DocumentKind, Of};

/// What the reply is, and which rule said so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judgement {
    /// What the reply is.
    pub means: Means,
    /// The id of the rule that decided it.
    pub rule: String,
    /// The vendor the reply came through.
    pub vendor: Option<String>,
    /// A `challenged` reply's kind of check; an `incomplete` one's when its rule names one.
    pub check: Option<Check>,
    /// Where the page draws its kind of check.
    pub drawn_in: Option<String>,
    /// The response's `Retry-After`, from now, when it says one.
    pub retry_after_ms: Option<u64>,
    /// The deciding rule is one of a live page's own requests (`of: own-request`): the page itself
    /// opened.
    pub own_requests: bool,
}

impl Judgement {
    /// The judgement as a step records it: `None` (no rule held) is a whole page.
    pub fn verdict(judgement: Option<&Judgement>) -> Verdict {
        match judgement {
            None => Verdict::whole(),
            Some(j) => Verdict {
                means: Some(j.means),
                rule: Some(j.rule.clone()),
                vendor: j.vendor.clone(),
                check: j.check.as_ref().map(|c| c.id.clone()),
            },
        }
    }
}

/// A look at a document that may still be streaming.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    /// No more of the document can change the judgement (`None`: whole).
    Settled(Option<Judgement>),
    /// Rules still open could change it: read more.
    Open,
}

/// The reply as the rules read it besides its document.
#[derive(Debug)]
pub struct Reply<'a> {
    /// The response's status.
    pub status: u16,
    /// The response's headers.
    pub headers: &'a HeaderMap,
    /// The address the step asked for.
    pub asked_url: &'a str,
    /// The address the reply came from, after redirects.
    pub final_url: &'a str,
}

/// A document longer than this is parsed, and its tree conditions evaluated, off the caller's task.
const PARSED_ASIDE_ABOVE: usize = 64 << 10;

/// The judging of one document by one rule set.
pub struct Judging {
    rules: Arc<Compiled>,
    reply: Replied,
    slots: Vec<Slot>,
    /// The rules that failed for good, by their place in the set.
    failed: Vec<bool>,
    now_ms: u64,
    /// Tells tracking parameters in the addresses.
    cleaner: Arc<dyn UrlCleaner>,
    /// What the page's browser drew of it, when it said.
    drawing: Option<Arc<Drawing>>,
}

impl std::fmt::Debug for Judging {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Judging")
            .field("rules", &self.rules)
            .field("slots", &self.slots)
            .field("failed", &self.failed)
            .field("now_ms", &self.now_ms)
            .field("drawing", &self.drawing)
            .finish_non_exhaustive()
    }
}

impl Judging {
    /// `document`: the kind of the document the inspector reads (`None` for a body that is no
    /// HTML).
    pub(crate) fn new(
        rules: Arc<Compiled>,
        response: Reply<'_>,
        document: Option<DocumentKind>,
        now_ms: u64,
        cleaner: Arc<dyn UrlCleaner>,
    ) -> Self {
        let reply = Replied {
            status: response.status,
            cookies: cookie_names(response.headers).map(str::to_string).collect(),
            headers: response.headers.clone(),
            document,
            asked_url: response.asked_url.to_string(),
            final_url: response.final_url.to_string(),
            sent_home: sent_home(response.asked_url, response.final_url, cleaner.as_ref()),
            check_address: check_address(response.asked_url, response.final_url, &rules.lists),
            way_back: way_back(response.asked_url, response.final_url),
            measurements: None,
            loading: None,
            own: Vec::new(),
        };
        let slots = vec![Slot::default(); rules.rules().slots()];
        let failed = vec![false; rules.rules().len()];
        Self {
            rules,
            reply,
            slots,
            failed,
            now_ms,
            cleaner,
            drawing: None,
        }
    }

    /// Judge a page a browser drew by what it drew of it.
    #[must_use]
    pub fn drawn(mut self, drawing: Drawing) -> Self {
        self.drawing = Some(Arc::new(drawing));
        self
    }

    /// Judge a live page: with what the scraper that ran it measured of it.
    #[must_use]
    pub fn measured(mut self, measurements: Measurements) -> Self {
        self.reply.loading = self.rules.ready().of(&measurements).loading;
        self.reply.measurements = Some(measurements);
        self
    }

    /// Judge a live page with its own requests its site did not serve as asked.
    #[must_use]
    pub fn own_requests(mut self, requests: &[OwnRequest]) -> Self {
        self.reply.own = own::held(&self.rules, requests, self.cleaner.as_ref());
        self
    }

    /// The judgement if what the inspector has read settles it.
    ///
    /// # Errors
    /// [`Unjudged::Tokenizer`] for markup the tokenizer could not read.
    pub fn look(&mut self, inspector: &Inspector) -> Result<Look, Unjudged> {
        inspector.tokenized()?;
        let facts = inspector.facts();
        judge(
            &self.rules,
            &self.reply,
            &facts,
            &mut self.slots,
            Some(&mut self.failed),
            Layers::default(),
            self.now_ms,
        )
    }

    /// The judgement of what the inspector has read, taken as the whole document; `chunks`.
    ///
    /// # Errors
    /// [`Unjudged::Tokenizer`] for markup the tokenizer could not read.
    ///
    /// # Panics
    /// When the inspector has read neither past what tells how the document is read nor to its end.
    pub async fn conclude(
        &mut self,
        inspector: &mut Inspector,
        chunks: &[Bytes],
    ) -> Result<Option<Judgement>, Unjudged> {
        inspector.tokenized()?;
        let sniffed = inspector
            .sniffed()
            .expect("a document concluded is read past its first bytes or to its end");
        let document = Document::new(chunks, inspector.inspected(), sniffed);
        let cheap = {
            let facts = inspector.facts();
            judge(
                &self.rules,
                &self.reply,
                &facts,
                &mut self.slots,
                None,
                Layers {
                    forced: true,
                    body: Some(&document),
                    page: None,
                },
                self.now_ms,
            )
        }?;
        if let Look::Settled(judgement) = cheap {
            return Ok(judgement);
        }
        let parsed = Parsed {
            rules: self.rules.clone(),
            reply: self.reply.clone(),
            slots: std::mem::take(&mut self.slots),
            now_ms: self.now_ms,
            cleaner: self.cleaner.clone(),
            drawing: self.drawing.clone(),
            collected: inspector.collected(),
            document,
        };
        let (slots, judgement) = if parsed.document.len() > PARSED_ASIDE_ABOVE {
            match tokio::task::spawn_blocking(move || parsed.judge()).await {
                Ok(judged) => judged,
                Err(e) => std::panic::resume_unwind(e.into_panic()),
            }
        } else {
            parsed.judge()
        };
        self.slots = slots;
        judgement
    }
}

/// A judging the cheaper layers left open, with the document to parse.
struct Parsed {
    rules: Arc<Compiled>,
    reply: Replied,
    slots: Vec<Slot>,
    now_ms: u64,
    cleaner: Arc<dyn UrlCleaner>,
    drawing: Option<Arc<Drawing>>,
    collected: Collected,
    document: Document,
}

impl Parsed {
    fn judge(mut self) -> (Vec<Slot>, Result<Option<Judgement>, Unjudged>) {
        let html = self.document.text();
        let pages = self.rules.pages();
        let tree = pages.parse(&html);
        let reading = Reading::new(
            pages,
            tree.as_ref(),
            &self.rules.lists,
            self.cleaner.as_ref(),
        )
        .drawn(self.drawing.as_deref(), self.document.whole());
        let facts = self.collected.facts();
        let look = judge(
            &self.rules,
            &self.reply,
            &facts,
            &mut self.slots,
            None,
            Layers {
                forced: true,
                body: Some(&self.document),
                page: Some(&reading),
            },
            self.now_ms,
        );
        drop(facts);
        let judgement = look.map(|look| match look {
            Look::Settled(judgement) => judgement,
            Look::Open => unreachable!("every condition is final once the document is parsed"),
        });
        (self.slots, judgement)
    }
}

/// How far a judging's layers reach beyond the reply and the facts read so far.
#[derive(Default)]
struct Layers<'a> {
    /// The facts are taken as final: the document is whole, or all of it that is read.
    forced: bool,
    /// The document as read, once it is whole.
    body: Option<&'a Document>,
    /// The parsed document, once there is one.
    page: Option<&'a Reading<'a>>,
}

/// The judgement of a reply by `rules`, as far as its layers reach.
fn judge(
    rules: &Compiled,
    reply: &Replied,
    facts: &Facts,
    slots: &mut [Slot],
    mut failed: Option<&mut Vec<bool>>,
    layers: Layers<'_>,
    now_ms: u64,
) -> Result<Look, Unjudged> {
    let set = rules.rules();
    let all = set.rules();
    let mut eval = Eval {
        reply,
        facts,
        slots,
        forced: layers.forced,
        body: layers.body,
        page: layers.page,
    };
    // A live page still loading is incomplete (`crate::judge::ready`), decided where a rule of its
    // name would rank.
    let loading = reply.loading.map(super::super::ready::Loading::rule);
    let ranks_after = |r: &Ready, loading: &str| {
        r.rule.vendor.is_none()
            && (r.rule.means > Some(Means::Incomplete)
                || (r.rule.means == Some(Means::Incomplete) && r.rule.id.as_str() > loading))
    };
    let mut deciding = None;
    let mut still_loading = None;
    for &i in set.by_rank() {
        if let Some(loading) = &loading
            && ranks_after(&all[i], loading)
        {
            still_loading = Some(loading.clone());
            break;
        }
        if failed.as_ref().is_some_and(|failed| failed[i]) {
            continue;
        }
        match eval.rule(&all[i])? {
            Tri::Holds => {
                deciding = Some(&all[i]);
                break;
            }
            Tri::Open => return Ok(Look::Open),
            Tri::Fails => {
                if let Some(failed) = failed.as_mut() {
                    failed[i] = true;
                }
            }
        }
    }
    if deciding.is_none() && still_loading.is_none() {
        still_loading = loading;
    }
    let (means, rule, mut vendor, check, own_requests) = match (deciding, still_loading) {
        (Some(deciding), _) => (
            deciding.rule.means.expect("deciding rules mean something"),
            deciding.rule.id.clone(),
            deciding.rule.vendor.clone(),
            deciding.check.clone(),
            deciding.rule.of == Of::OwnRequest,
        ),
        (None, Some(loading)) => (Means::Incomplete, loading, None, None, false),
        (None, None) => return Ok(Look::Settled(None)),
    };
    // The vendor the reply came through.
    if vendor.is_none() {
        for &i in set.vendor_only() {
            match eval.rule(&all[i])? {
                Tri::Holds => {
                    vendor.clone_from(&all[i].rule.vendor);
                    break;
                }
                Tri::Open => return Ok(Look::Open),
                Tri::Fails => {}
            }
        }
    }
    let drawn_in = vendor
        .as_deref()
        .zip(check.as_ref())
        .and_then(|(vendor, check)| rules.drawn_in(vendor, check.id.as_str()))
        .map(str::to_string);
    Ok(Look::Settled(Some(Judgement {
        means,
        rule,
        vendor,
        check,
        drawn_in,
        retry_after_ms: reply
            .headers
            .get(RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| retry_after_ms(v, now_ms)),
        own_requests,
    })))
}

/// The base seed's judging, for this module's tests.
#[cfg(test)]
#[path = "../../../../tests/support/judge/judging/judgement/mod.rs"]
mod sample;
#[cfg(test)]
#[path = "../../../../tests/unit/judge/judging/judgement/mod.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../../tests/live/judge/judging/judgement/mod.rs"]
mod live;
