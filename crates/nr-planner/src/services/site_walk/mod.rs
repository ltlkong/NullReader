//! The site walk: a crawl's or map's turns.

mod hear;
pub(crate) mod running;
/// The crawl and map stand-ins shared by their modules' tests and the intake's.
#[cfg(test)]
#[path = "../../../tests/support/services/site_walk/mod.rs"]
pub(crate) mod sample;

use std::sync::Arc;

use nr_shared::clients::ClientError;
use nr_shared::model::{
    Artifact, FailureReason, Format, Plan, Selectors, TaskEnd, TaskId, TaskResult, TaskSpec,
    TaskTypeSpec,
};
use nr_shared::site::UrlCleaner;
use nr_shared::tasks::{TaskSnapshot, decide};
use nr_shared::time::Clock;
use url::Url;

use self::running::{Ask, Decided, Over, Rules, Running};
use crate::services::addresses::Writing;
use crate::services::child_files::{self, Files, ReadError};
use crate::services::crawl::{self, PatternError, Patterns};
use crate::services::map::{self, MAP, MapList};
use crate::services::parent::{Child, Closed, Cut, Turned, child, cut_of, first_plan};

/// What a parent's children are asked for besides its request's own formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reads {
    /// A page is asked for its links (`planner.formats.links`).
    pub links: bool,
    /// The site's robots.txt or its sitemap files are read.
    pub files: bool,
}

/// What the children of a parent of `kind`, starting at `start` within `under` (none: the whole
/// site), are asked for besides its request's formats.
pub(crate) fn reads(kind: &TaskTypeSpec, start: &Url, under: Option<&Url>) -> Reads {
    match kind {
        TaskTypeSpec::Crawl(request) => crawl::reads(request, start, under),
        TaskTypeSpec::Map(request) => map::reads(request),
        TaskTypeSpec::Scrape | TaskTypeSpec::Search(_) => Reads {
            links: false,
            files: false,
        },
    }
}

/// Plans parents' children: what it reads and writes by, held for every turn.
#[derive(Clone)]
pub(crate) struct SiteWalkService {
    /// Where the children's artifacts are read and a map's list written.
    files: Arc<dyn Files>,
    /// The URL cleaning rules every address is written by.
    cleaner: Arc<dyn UrlCleaner>,
    /// `planner.allow_private_hosts`.
    allow_private: bool,
    /// The format a page's links are read by (`planner.formats.links`).
    links: Format,
    /// The format a sitemap file's addresses are read by (`planner.formats.sitemap`).
    sitemap: Format,
    /// The time a scrape is given, which every child is given from when it is made, as any scrape.
    scrape_deadline_ms: u64,
    /// The clock the children's ids are made by.
    clock: Clock,
}

impl std::fmt::Debug for SiteWalkService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SiteWalkService")
            .field("allow_private", &self.allow_private)
            .field("links_format", &self.links)
            .field("sitemap_format", &self.sitemap)
            .field("scrape_deadline_ms", &self.scrape_deadline_ms)
            .finish_non_exhaustive()
    }
}

/// Why a turn could not be decided.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SiteWalkError {
    /// Its state, or a map's list, does not read or write as JSON.
    #[error("{what} does not read or write as JSON")]
    Json {
        what: &'static str,
        #[source]
        source: serde_json::Error,
    },
    /// Its state is kept with no plan.
    #[error("its state is kept with no plan")]
    NoPlan,
    /// Its state is not of its kind, or it is no crawl or map.
    #[error("its state is not of its kind")]
    Kind,
    /// A child's end does not hold what the parent asked of it.
    #[error("child {task} ended {what}")]
    End { task: TaskId, what: String },
    /// An artifact a child stored could not be read, or is not of its format's shape.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// A map's list could not be stored.
    #[error("the map's list could not be stored")]
    Store(#[source] ClientError),
    /// A crawl's patterns do not compile (its request was checked).
    #[error("its patterns do not compile")]
    Patterns(#[source] PatternError),
    /// An address it keeps is none the planner writes.
    #[error("{0} is no address the planner writes")]
    Address(String),
}

impl SiteWalkService {
    /// The site walk, reading and writing in `files`, writing addresses by `cleaner`, reading a
    /// page's links by the links format and a sitemap file's addresses by the sitemap format, each
    /// child given the time a scrape is given (`scrape_deadline_ms`).
    pub(crate) fn new(
        files: Arc<dyn Files>,
        cleaner: Arc<dyn UrlCleaner>,
        allow_private: bool,
        links: Format,
        sitemap: Format,
        scrape_deadline_ms: u64,
        clock: Clock,
    ) -> Self {
        Self {
            files,
            cleaner,
            allow_private,
            links,
            sitemap,
            scrape_deadline_ms,
            clock,
        }
    }

    /// The turn of the parent `task`, read whole, at `now_ms`.
    ///
    /// # Errors
    /// [`SiteWalkError`]: its state does not read, an artifact a child stored cannot be read, a map's
    /// list cannot be stored.
    pub(crate) async fn turn(
        &self,
        task: &TaskSnapshot,
        now_ms: u64,
    ) -> Result<Turned, SiteWalkError> {
        let spec = &task.spec;
        let patterns = patterns(spec)?;
        let rules = self.rules(spec, &patterns, now_ms);
        let mut new_id = || self.clock.new_id();
        let (running, mut plan, mut made) = match Self::start(&rules, task, now_ms, &mut new_id)? {
            Started::Running(running, plan, made) => (running, plan, made),
            Started::Over(plan, over) => {
                return self.close(spec, plan, over, now_ms).await.map(Turned::from);
            }
        };
        let pending = running.pending(&rules, &task.child_ends)?;
        let heard = hear::hear(self.files.as_ref(), pending, &self.links, &self.sitemap).await?;
        let cut = cut_of(task);
        let ends = task.child_ends.iter().cloned().zip(heard);
        match running.turn(&rules, ends, cut.as_ref(), &mut new_id, &mut plan.notes)? {
            Decided::Goes(running, more) => {
                made.extend(more);
                let pace_due_at_ms = running.pace_due(&rules);
                let children = made
                    .iter()
                    .map(|(id, ask)| {
                        let deadline_at_ms = now_ms + self.scrape_deadline_ms;
                        let asked = Child {
                            url: &ask.addr.url,
                            formats: ask.formats.clone(),
                            selectors: Selectors::new(),
                        };
                        child(spec, task.traffic_bytes, *id, asked, now_ms, deadline_at_ms)
                            .map_err(|_| SiteWalkError::Address(ask.addr.url.clone()))
                    })
                    .collect::<Result<_, _>>()?;
                Ok(Turned::Write {
                    plan,
                    state: kept(&running)?,
                    children,
                    pace_due_at_ms,
                })
            }
            Decided::Over(over) => self.close(spec, plan, over, now_ms).await.map(Turned::from),
        }
    }

    /// Closes the parent `task` at `now_ms` as at its deadline, with what it got, because its turns
    /// could not go on.
    ///
    /// # Errors
    /// [`SiteWalkError`]: its state does not read, a map's list cannot be stored.
    pub(crate) async fn cut(
        &self,
        task: &TaskSnapshot,
        why: &str,
        now_ms: u64,
    ) -> Result<Closed, SiteWalkError> {
        let spec = &task.spec;
        let patterns = patterns(spec)?;
        let rules = self.rules(spec, &patterns, now_ms);
        let mut new_id = || self.clock.new_id();
        let (running, plan) = match Self::start(&rules, task, now_ms, &mut new_id)? {
            Started::Running(running, plan, _) => (running, plan),
            Started::Over(plan, over) => return self.close(spec, plan, over, now_ms).await,
        };
        let cut = Cut {
            why: format!("the planner could not go on: {why}"),
            reason: FailureReason::Unavailable,
        };
        let over = running.close(&rules, Some(&cut))?;
        self.close(spec, plan, over, now_ms).await
    }

    /// The rules a turn of `spec`'s parent made at `now_ms` decides by.
    fn rules<'a>(&'a self, spec: &'a TaskSpec, patterns: &'a Patterns, now_ms: u64) -> Rules<'a> {
        Rules {
            spec,
            links: &self.links,
            sitemap: &self.sitemap,
            writing: Writing {
                cleaner: self.cleaner.as_ref(),
                allow_private: self.allow_private,
            },
            patterns,
            now_ms,
        }
    }

    /// Where the parent `task` stands as a turn starts: running, or over at its first turn.
    fn start(
        rules: &Rules<'_>,
        task: &TaskSnapshot,
        now_ms: u64,
        new_id: &mut dyn FnMut() -> TaskId,
    ) -> Result<Started, SiteWalkError> {
        Ok(match task.parent_state.as_deref() {
            None => {
                let plan = first_plan(&task.spec, now_ms);
                match Running::begin(rules, new_id)? {
                    Decided::Goes(running, made) => Started::Running(running, plan, made),
                    Decided::Over(over) => Started::Over(plan, over),
                }
            }
            Some(kept) => Started::Running(
                serde_json::from_str(kept).map_err(|source| SiteWalkError::Json {
                    what: "its state",
                    source,
                })?,
                task.plan.clone().ok_or(SiteWalkError::NoPlan)?,
                Vec::new(),
            ),
        })
    }

    /// Closes the parent that is `over`: its result, and its plan with its closing words its last
    /// note.
    async fn close(
        &self,
        spec: &TaskSpec,
        mut plan: Plan,
        over: Over,
        now_ms: u64,
    ) -> Result<Closed, SiteWalkError> {
        let (result, words) = self.ended(spec, over, now_ms).await?;
        plan.notes.push(words);
        Ok(Closed { plan, result })
    }

    /// The result a parent that is `over` ends with, and its closing words.
    async fn ended(
        &self,
        spec: &TaskSpec,
        over: Over,
        now_ms: u64,
    ) -> Result<(TaskResult, String), SiteWalkError> {
        let done = |artifacts, pages| TaskResult::Success {
            task_id: spec.id,
            total_ms: now_ms.saturating_sub(spec.created_at_ms),
            artifacts,
            scraper: None,
            pages,
            not_made: Vec::new(),
        };
        Ok(match over {
            Over::Pages { pages, words } => (done(Vec::new(), pages), words),
            Over::List { list, words } => (
                done(vec![self.store(spec.id, &list).await?], Vec::new()),
                words,
            ),
            Over::Failed(failure) => {
                let words = failure.message.clone();
                (
                    decide::failed(spec, failure, TaskEnd::Closed, now_ms),
                    words,
                )
            }
        })
    }

    /// Stores map `task`'s list under a key of its own, as a producer stores its output.
    async fn store(&self, task: TaskId, list: &MapList) -> Result<Artifact, SiteWalkError> {
        let body = serde_json::to_vec(list).map_err(|source| SiteWalkError::Json {
            what: "the map's list",
            source,
        })?;
        child_files::store(self.files.as_ref(), task, &MAP, body)
            .await
            .map_err(SiteWalkError::Store)
    }
}

/// Where a parent stands as a turn starts ([`SiteWalkService::start`]).
enum Started {
    /// Running, with its plan and the children its first turn asks (none on a later turn).
    Running(Running, Plan, Vec<(TaskId, Ask)>),
    /// Over at its first turn.
    Over(Plan, Over),
}

/// A crawl's patterns, compiled (its request was checked); none for a map.
fn patterns(spec: &TaskSpec) -> Result<Patterns, SiteWalkError> {
    match &spec.type_spec {
        TaskTypeSpec::Crawl(request) => {
            Patterns::compile(&request.include, &request.exclude).map_err(SiteWalkError::Patterns)
        }
        TaskTypeSpec::Map(_) | TaskTypeSpec::Scrape | TaskTypeSpec::Search(_) => {
            Ok(Patterns::default())
        }
    }
}

/// The state kept, as JSON.
fn kept(state: &Running) -> Result<String, SiteWalkError> {
    serde_json::to_string(state).map_err(|source| SiteWalkError::Json {
        what: "its state",
        source,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/services/site_walk/mod.rs"]
mod tests;
