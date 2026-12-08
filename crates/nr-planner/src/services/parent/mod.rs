//! What every parent (crawl, map, search, batch) shares: its traffic, its turn (its state and plan
//! read and kept, the cut, the children it makes), its end (its result and closing words), its
//! errors, and the one dispatch of its turns ([`Parents`]); and where its turns read what its
//! children brought and write its list ([`files`]).

pub(crate) mod files;

/// A parent's request and its children's ends, for the tests of every parent's module and the
/// intake's.
#[cfg(test)]
#[path = "../../../tests/support/services/parent/mod.rs"]
pub(crate) mod sample;

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use nr_shared::api::client::ClientError;
use nr_shared::model::{
    Action, Artifact, BatchPage, Country, CountryChoice, CrawlPage, Failure, FailureReason, Format,
    Plan, Selectors, SiteKeys, TaskEnd, TaskId, TaskResult, TaskSpec, TaskTypeSpec,
};
use nr_shared::site::UrlCleaner;
use nr_shared::stores::BusError;
use nr_shared::tasks::{TRAFFIC_LIMIT_BYTES, TaskSnapshot, traffic_left};
use nr_shared::time::Clock;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use self::files::ReadError;
use crate::services::addresses::{Addr, Writing};
use crate::services::batch::BatchService;
use crate::services::search::{self, SearchService};
use crate::services::site_walk::SiteWalkService;
use crate::services::site_walk::crawl::PatternError;
use crate::services::site_walk::sitemaps::MOST_FILES;

/// The bytes a task of `kind` may send and receive through the exits.
pub(crate) fn traffic_limit(kind: &TaskTypeSpec) -> u64 {
    let pages = match kind {
        TaskTypeSpec::Scrape => 1,
        TaskTypeSpec::Crawl(request) => u64::from(request.limit),
        TaskTypeSpec::Map(_) => 1 + MOST_FILES as u64,
        TaskTypeSpec::Search(request) => u64::from(search::most_pages(request)),
        TaskTypeSpec::Batch(request) => request.urls.len() as u64,
        // Its file was uploaded: it sends and receives nothing through an exit.
        TaskTypeSpec::Parse(_) => 0,
    };
    pages * TRAFFIC_LIMIT_BYTES
}

/// The turns of one type of parent.
#[async_trait]
pub(crate) trait ParentTurns: Send + Sync {
    /// The turn of the parent `task`, read whole, at `now_ms`.
    async fn turn(&self, task: &TaskSnapshot, now_ms: u64) -> Result<Turned, ParentError>;

    /// The parent `task` closed at `now_ms`, `cut` before it is over by its own rules, with what it
    /// got.
    async fn cut(&self, task: &TaskSnapshot, cut: &Cut, now_ms: u64)
    -> Result<Closed, ParentError>;
}

/// Every type of parent's turns, chosen by the parent's type.
#[derive(Clone)]
pub(crate) struct Parents {
    /// A crawl's and a map's.
    site_walk: SiteWalkService,
    search: SearchService,
    batch: BatchService,
}

impl std::fmt::Debug for Parents {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parents").finish_non_exhaustive()
    }
}

impl Parents {
    pub(crate) fn new(
        site_walk: SiteWalkService,
        search: SearchService,
        batch: BatchService,
    ) -> Self {
        Self {
            site_walk,
            search,
            batch,
        }
    }

    /// The turns of a parent of `kind`; none for a task that is no parent.
    pub(crate) fn of(&self, kind: &TaskTypeSpec) -> Option<&dyn ParentTurns> {
        match kind {
            TaskTypeSpec::Crawl(_) | TaskTypeSpec::Map(_) => Some(&self.site_walk),
            TaskTypeSpec::Search(_) => Some(&self.search),
            TaskTypeSpec::Batch(_) => Some(&self.batch),
            TaskTypeSpec::Scrape | TaskTypeSpec::Parse(_) => None,
        }
    }
}

/// Why a parent's turn could not be decided.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ParentError {
    /// Its state, or its list, does not read or write as JSON.
    #[error("{what} does not read or write as JSON")]
    Json {
        what: &'static str,
        #[source]
        source: serde_json::Error,
    },
    /// Its state is kept with no plan.
    #[error("its state is kept with no plan")]
    NoPlan,
    /// It, or its state, is not of the type whose turns it was given to.
    #[error("it, or its state, is not of its type")]
    Kind,
    /// A child's end does not hold what the parent asked of it.
    #[error("child {task} ended {what}")]
    End { task: TaskId, what: &'static str },
    /// An artifact a child stored could not be read, or is not of its format's shape.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// Its list (a map's, a search's) could not be stored.
    #[error("its list could not be stored")]
    Store(#[source] ClientError),
    /// A crawl's patterns do not compile (its request was checked).
    #[error("its patterns do not compile")]
    Patterns(#[source] PatternError),
    /// An address it keeps is none the planner writes.
    #[error("{0} is no address the planner writes")]
    Address(String),
    /// The countries the exits serve could not be read (a batch's children's).
    #[error("the healthy seeds could not be read")]
    Seeds(#[source] BusError),
    /// A batch closed with no page collected, its first page still open and nothing cutting it.
    #[error("it closed with no page collected and its first page still open")]
    Open,
}

/// What a parent's turn comes to.
#[derive(Debug)]
pub(crate) enum Turned {
    /// It goes on: its plan and state to keep, the children it makes, in the order asked, and, for
    /// a crawl its robots.txt paces that holds a child back, when the next is due (unix ms).
    Write {
        plan: Plan,
        state: String,
        children: Vec<TaskSpec>,
        pace_due_at_ms: Option<u64>,
    },
    /// It is over: it is set to end in one write.
    Close(Closed),
}

/// A parent closed: set to end with `result` in one write, its closing words its plan's last note.
#[derive(Debug)]
pub(crate) struct Closed {
    pub plan: Plan,
    pub result: TaskResult,
}

/// Why a parent is closed before it is over by its own rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cut {
    /// In words.
    pub why: String,
    pub reason: FailureReason,
}

impl Cut {
    /// A parent whose turns erred every try, the last for `why`: closed as at its deadline.
    pub(crate) fn could_not_go_on(why: &str) -> Self {
        Self {
            why: format!("the planner could not go on: {why}"),
            reason: FailureReason::Unavailable,
        }
    }

    /// The parent's failure, when it got nothing: `<words>: <why>`.
    pub(crate) fn failure(&self, words: &str) -> Failure {
        Failure::new(self.reason, format!("{words}: {}", self.why))
    }
}

/// Why the parent `task` closes before it is over by its own rules: its deadline, or its traffic.
pub(crate) fn cut_of(task: &TaskSnapshot) -> Option<Cut> {
    let spec = &task.spec;
    if task.deadline_passed {
        return Some(Cut {
            why: format!(
                "its task's time ran out ({} ms)",
                spec.deadline_at_ms.saturating_sub(spec.created_at_ms)
            ),
            reason: FailureReason::Timeout,
        });
    }
    (traffic_left(spec, task.traffic_bytes) == 0).then(|| Cut {
        why: format!(
            "its task reached its limit of traffic: {} bytes sent and received through the exits, of {}",
            task.traffic_bytes, spec.traffic_limit_bytes
        ),
        reason: FailureReason::UsageLimit,
    })
}

/// How a parent ends by its own rules: what it delivers (`D`, its type's), with its closing words,
/// or its failure.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Over<D> {
    Delivered { delivered: D, words: String },
    Failed(Failure),
}

/// What a parent that ends SUCCESS delivers.
#[derive(Debug)]
pub(crate) enum Delivered {
    /// A crawl's pages.
    Pages(Vec<CrawlPage>),
    /// A map's or a search's list, stored.
    List(Artifact),
    /// A batch's page of each address.
    Results(Vec<BatchPage>),
}

/// What every parent's children are made by, and the addresses it is given written by.
#[derive(Clone)]
pub(crate) struct Making {
    /// The URL cleaning rules every address is written by.
    cleaner: Arc<dyn UrlCleaner>,
    /// `planner.allow_private_hosts`.
    allow_private: bool,
    /// The time a scrape is given, which every child is given from when it is made.
    scrape_deadline_ms: u64,
    /// The clock the children's ids are made by.
    clock: Clock,
}

impl std::fmt::Debug for Making {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Making")
            .field("allow_private", &self.allow_private)
            .field("scrape_deadline_ms", &self.scrape_deadline_ms)
            .finish_non_exhaustive()
    }
}

impl Making {
    /// Children made by `clock`, each given `scrape_deadline_ms` from when it is made, the
    /// addresses written by `cleaner`.
    pub(crate) fn new(
        cleaner: Arc<dyn UrlCleaner>,
        allow_private: bool,
        scrape_deadline_ms: u64,
        clock: Clock,
    ) -> Self {
        Self {
            cleaner,
            allow_private,
            scrape_deadline_ms,
            clock,
        }
    }

    /// How an address a parent is given is written.
    pub(crate) fn writing(&self) -> Writing<'_> {
        Writing {
            cleaner: self.cleaner.as_ref(),
            allow_private: self.allow_private,
        }
    }

    /// A new child's id.
    pub(crate) fn new_id(&self) -> TaskId {
        self.clock.new_id()
    }

    /// The time now (unix ms).
    pub(crate) fn now_ms(&self) -> u64 {
        self.clock.now_ms()
    }

    /// Sleep until the clock reads `at_ms` (unix ms).
    pub(crate) async fn sleep_until_ms(&self, at_ms: u64) {
        self.clock.sleep_until_ms(at_ms).await;
    }
}

/// What a parent asks a child for.
pub(crate) struct Child<'a> {
    /// The child's id.
    pub id: TaskId,
    /// Its address, as the planner wrote it, and its origin, as the writing gave it.
    pub url: &'a str,
    pub origin: &'a str,
    /// Its address as asked (a batch's, as its request sent it; else `url`).
    pub original_url: &'a str,
    pub formats: Vec<Format>,
    pub actions: Vec<Action>,
    pub selectors: Selectors,
    /// Its country (a batch's child's, chosen by its own URL; else its parent's), and how it was
    /// chosen.
    pub country: Country,
    pub country_chosen: CountryChoice,
}

impl<'a> Child<'a> {
    /// The child `id` of `parent` at `addr`, asked for `formats` with `selectors` and no actions,
    /// in its parent's country.
    pub(crate) fn of(
        parent: &TaskSpec,
        id: TaskId,
        addr: &'a Addr,
        formats: Vec<Format>,
        selectors: Selectors,
    ) -> Self {
        Self {
            id,
            url: &addr.url,
            origin: &addr.origin,
            original_url: &addr.url,
            formats,
            actions: Vec::new(),
            selectors,
            country: parent.country,
            country_chosen: parent.country_chosen.clone(),
        }
    }
}

/// What a parent keeps between its turns: its type's state, and what of its traffic each child
/// still open was given.
#[derive(Serialize, Deserialize)]
struct Kept<T> {
    of: T,
    given: BTreeMap<TaskId, u64>,
}

/// A parent's turn: the parent as read whole, its plan, and the traffic its children open hold.
#[derive(Debug)]
pub(crate) struct Turn<'a> {
    pub task: &'a TaskSnapshot,
    /// When the turn is made; what the parent's time is reckoned to when it ends.
    pub now_ms: u64,
    /// Its plan: as the turn before kept it, or its first.
    pub plan: Plan,
    /// What of the parent's traffic each child still open was given.
    given: BTreeMap<TaskId, u64>,
}

impl<'a> Turn<'a> {
    /// The turn of the parent `task` at `now_ms`, and its state as the turn before kept it (none at
    /// its first).
    ///
    /// # Errors
    /// [`ParentError`]: its state does not read, or is kept with no plan.
    pub(crate) fn begin<T: DeserializeOwned>(
        task: &'a TaskSnapshot,
        now_ms: u64,
    ) -> Result<(Self, Option<T>), ParentError> {
        let (state, plan, mut given) = match task.parent_state.as_deref() {
            None => (None, first_plan(&task.spec, now_ms), BTreeMap::new()),
            Some(kept) => {
                let kept: Kept<T> =
                    serde_json::from_str(kept).map_err(|source| ParentError::Json {
                        what: "its state",
                        source,
                    })?;
                let plan = task.plan.clone().ok_or(ParentError::NoPlan)?;
                (Some(kept.of), plan, kept.given)
            }
        };
        // A child that ended holds none of it: what it used is counted in the parent's traffic.
        for end in &task.child_ends {
            given.remove(&end.task_id);
        }
        let turn = Self {
            task,
            now_ms,
            plan,
            given,
        };
        Ok((turn, state))
    }

    /// The parent's spec.
    pub(crate) fn spec(&self) -> &'a TaskSpec {
        &self.task.spec
    }

    /// Why the parent closes before it is over by its own rules ([`cut_of`]).
    pub(crate) fn cut(&self) -> Option<Cut> {
        cut_of(self.task)
    }

    /// The children `asks`, made now: each given a scrape's time from now, and an equal share of
    /// the parent's traffic its children still open do not hold, a page's at most
    /// ([`TRAFFIC_LIMIT_BYTES`]). So the parent's traffic limit holds.
    pub(crate) fn make(&mut self, making: &Making, asks: Vec<Child<'_>>) -> Vec<TaskSpec> {
        let spec = &self.task.spec;
        let held: u64 = self.given.values().sum();
        let left = traffic_left(spec, self.task.traffic_bytes).saturating_sub(held);
        let share = TRAFFIC_LIMIT_BYTES.min(left / asks.len().max(1) as u64);
        let deadline_at_ms = self.now_ms + making.scrape_deadline_ms;
        asks.into_iter()
            .map(|ask| {
                self.given.insert(ask.id, share);
                TaskSpec {
                    id: ask.id,
                    type_spec: TaskTypeSpec::Scrape,
                    parent: Some(spec.id),
                    url: Some(ask.url.to_owned()),
                    original_url: Some(ask.original_url.to_owned()),
                    origin: Some(ask.origin.to_owned()),
                    formats: ask.formats,
                    country: ask.country,
                    country_chosen: ask.country_chosen,
                    actions: ask.actions,
                    selectors: ask.selectors,
                    deadline_at_ms,
                    traffic_limit_bytes: share,
                    created_at_ms: self.now_ms,
                    reply_to: None,
                    max_age_ms: 0,
                }
            })
            .collect()
    }

    /// The parent goes on: its `state` kept, the `children` it made, and when a child its pace
    /// holds back is due.
    ///
    /// # Errors
    /// [`ParentError::Json`]: its state does not write.
    pub(crate) fn goes<T: Serialize>(
        self,
        state: &T,
        children: Vec<TaskSpec>,
        pace_due_at_ms: Option<u64>,
    ) -> Result<Turned, ParentError> {
        let kept = Kept {
            of: state,
            given: self.given,
        };
        let state = serde_json::to_string(&kept).map_err(|source| ParentError::Json {
            what: "its state",
            source,
        })?;
        Ok(Turned::Write {
            plan: self.plan,
            state,
            children,
            pace_due_at_ms,
        })
    }

    /// The parent closed SUCCESS, delivering `delivered`, `words` its closing words.
    pub(crate) fn delivers(self, delivered: Delivered, words: String) -> Closed {
        let (artifacts, pages, results) = match delivered {
            Delivered::Pages(pages) => (Vec::new(), pages, Vec::new()),
            Delivered::List(artifact) => (vec![artifact], Vec::new(), Vec::new()),
            Delivered::Results(results) => (Vec::new(), Vec::new(), results),
        };
        let result = TaskResult::Success {
            task_id: self.task.spec.id,
            total_ms: self.total_ms(),
            artifacts,
            scraper: None,
            pages,
            not_made: Vec::new(),
            results,
            served_from: None,
        };
        self.closes(result, words)
    }

    /// The parent closed FAILED with `failure`, its message the closing words.
    pub(crate) fn fails(self, failure: Failure) -> Closed {
        let words = failure.message.clone();
        self.fails_listing(failure, Vec::new(), words)
    }

    /// The parent closed FAILED with `failure`, listing a batch's `results`, `words` its closing
    /// words.
    pub(crate) fn fails_listing(
        self,
        failure: Failure,
        results: Vec<BatchPage>,
        words: String,
    ) -> Closed {
        let result = TaskResult::Failed {
            task_id: self.task.spec.id,
            total_ms: self.total_ms(),
            cause: failure,
            ended: TaskEnd::Closed,
            results,
        };
        self.closes(result, words)
    }

    /// From the parent's making until now.
    fn total_ms(&self) -> u64 {
        self.now_ms.saturating_sub(self.task.spec.created_at_ms)
    }

    fn closes(mut self, result: TaskResult, words: String) -> Closed {
        self.plan.notes.push(words);
        Closed {
            plan: self.plan,
            result,
        }
    }
}

/// A parent's plan as its first turn writes it.
fn first_plan(spec: &TaskSpec, now_ms: u64) -> Plan {
    Plan {
        site: SiteKeys {
            origin: spec.origin.clone().expect("a parent is made of an address"),
            template: None,
        },
        steps: Vec::new(),
        heard: Vec::new(),
        late: None,
        planned_at_ms: now_ms,
        notes: vec![spec.country_chosen.note(spec.country)],
        site_actions: None,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/parent/mod.rs"]
mod tests;
