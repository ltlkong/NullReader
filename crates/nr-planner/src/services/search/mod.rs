//! The search module: a search's turns, built like a map.

pub(crate) mod apis;
pub(crate) mod engines;
/// A search API stand-in, a search's request and its result page's end, for the search module's
/// tests and the requests'.
#[cfg(test)]
#[path = "../../../tests/support/services/search/mod.rs"]
pub(crate) mod sample;
mod searching;

use std::sync::Arc;
use std::time::Duration;

use nr_shared::clients::ClientError;
use nr_shared::error::chain;
use nr_shared::model::{
    ChildEnd, Ended, Failure, FailureReason, Format, FormatSpec, Plan, SearchSpec, TaskEnd, TaskId,
    TaskResult, TaskSpec, TaskTypeSpec, WaitedOn,
};
use nr_shared::site::{UrlCleaner, normalize};
use nr_shared::tasks::{TaskSnapshot, decide};
use nr_shared::time::Clock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use self::apis::{Hit, SearchApi, SearchApis};
use self::engines::{Engine, Form, Next};
use self::searching::{Over, Page, Searching};
use crate::services::child_files::{self, Files, ReadError};
use crate::services::parent::{Child, Closed, Cut, Turned, child, cut_of, first_plan};

/// A search's list, its one artifact.
pub(crate) const SEARCH: FormatSpec = FormatSpec::new("search", "json", "application/json", true);

/// How many result pages a search may read at most, as a multiple of the pages its `limit` fills.
const PAGES_PER_LIMIT: u32 = 2;

/// The result pages a search of `request` may read.
pub(crate) fn most_pages(request: &SearchSpec) -> u32 {
    engines::named(&request.engine).map_or(1, |engine| {
        PAGES_PER_LIMIT * engine.pages_for(request.limit)
    })
}

/// The engines and search APIs a request may name, in words, for a request that names another.
pub(crate) fn known(apis: &SearchApis) -> String {
    engines::ENGINES
        .iter()
        .map(|engine| engine.name)
        .chain(apis.names())
        .collect::<Vec<_>>()
        .join(", ")
}

/// A search's list, its one artifact (`search`, JSON).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct SearchList {
    /// The query, as searched.
    pub query: String,
    /// The engine or search API that answered it.
    pub engine: String,
    pub results: Vec<Hit>,
}

/// What a result page's file of that format holds that a search reads: each selector's value, by
/// name.
#[derive(Deserialize)]
struct SelectedValues {
    values: BTreeMap<String, Option<String>>,
}

/// Why a search's turn could not be decided.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SearchError {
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
    /// It is no search, or its engine is none the planner knows.
    #[error("it is no search of an engine the planner knows")]
    Kind,
    /// A result page that failed holds no failure.
    #[error("child {0} failed, with no failure")]
    End(TaskId),
    /// What a result page stored could not be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// Its list could not be stored.
    #[error("the search's list could not be stored")]
    Store(#[source] ClientError),
    /// A result page's address is none the planner writes.
    #[error("{0} is no address the planner writes")]
    Address(String),
}

/// Plans searches' children: what it reads and writes by, held for every turn.
#[derive(Clone)]
pub(crate) struct SearchService {
    /// Where the result pages' values are read and the list written.
    files: Arc<dyn Files>,
    /// The URL cleaning rules a result page's address is written by.
    cleaner: Arc<dyn UrlCleaner>,
    /// `planner.allow_private_hosts`.
    allow_private: bool,
    /// The format a result page is asked for and read by (`planner.formats.selected`).
    selected: Format,
    /// The third parties' search APIs.
    apis: SearchApis,
    /// The time a scrape is given, which every result page is given from when it is made.
    scrape_deadline_ms: u64,
    /// The clock the children's ids are made by.
    clock: Clock,
}

impl std::fmt::Debug for SearchService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SearchService")
            .field("selected_format", &self.selected)
            .field("apis", &self.apis)
            .finish_non_exhaustive()
    }
}

impl SearchService {
    /// The search module, reading and writing in `files`, writing result pages' addresses by
    /// `cleaner`, asking and reading them by the format given, each given the time a scrape is
    /// given (`scrape_deadline_ms`), with the search APIs `apis`.
    pub(crate) fn new(
        files: Arc<dyn Files>,
        cleaner: Arc<dyn UrlCleaner>,
        allow_private: bool,
        selected: Format,
        apis: SearchApis,
        scrape_deadline_ms: u64,
        clock: Clock,
    ) -> Self {
        Self {
            files,
            cleaner,
            allow_private,
            selected,
            apis,
            scrape_deadline_ms,
            clock,
        }
    }

    /// The turn of the search `task`, read whole, at `now_ms`.
    ///
    /// # Errors
    /// [`SearchError`]: its state does not read, what a result page stored cannot be read, its list
    /// cannot be stored.
    pub(crate) async fn turn(
        &self,
        task: &TaskSnapshot,
        now_ms: u64,
    ) -> Result<Turned, SearchError> {
        let spec = &task.spec;
        let request = request(spec)?;
        let cut = cut_of(task);
        let (mut searching, plan) = match task.parent_state.as_deref() {
            None => {
                let plan = first_plan(spec, now_ms);
                if let Some(api) = self.apis.get(&request.engine) {
                    return self.asked(spec, request, api.as_ref(), plan).await;
                }
                (Searching::default(), plan)
            }
            Some(kept) => (
                serde_json::from_str(kept).map_err(|source| SearchError::Json {
                    what: "its state",
                    source,
                })?,
                task.plan.clone().ok_or(SearchError::NoPlan)?,
            ),
        };
        let engine = engines::named(&request.engine).ok_or(SearchError::Kind)?;
        let mut next = (task.parent_state.is_none() && cut.is_none()).then(|| Next {
            offset: 0,
            url: engine.first_url(&request.query),
        });
        for end in &task.child_ends {
            if !searching.is_open(end.task_id) {
                continue;
            }
            let page = self.page(engine, end).await?;
            next = searching.take(engine, request, page);
        }
        if cut.is_some() || (next.is_none() && !searching.waits()) {
            let closed = self.close(spec, request, plan, searching.close(cut.as_ref()), now_ms);
            return closed.await.map(Turned::from);
        }
        let mut children = Vec::new();
        if let Some(next) = next {
            let id = self.clock.new_id();
            children.push(self.child(task, engine, id, &next.url, now_ms)?);
            searching.ask(id, next.offset);
        }
        Ok(Turned::Write {
            plan,
            state: serde_json::to_string(&searching).map_err(|source| SearchError::Json {
                what: "its state",
                source,
            })?,
            children,
            pace_due_at_ms: None,
        })
    }

    /// Closes the search `task` at `now_ms` as at its deadline, with what it got, because its turns
    /// could not go on.
    ///
    /// # Errors
    /// [`SearchError`]: its state does not read, its list cannot be stored.
    pub(crate) async fn cut(
        &self,
        task: &TaskSnapshot,
        why: &str,
        now_ms: u64,
    ) -> Result<Closed, SearchError> {
        let spec = &task.spec;
        let request = request(spec)?;
        let searching: Searching = match task.parent_state.as_deref() {
            None => Searching::default(),
            Some(kept) => serde_json::from_str(kept).map_err(|source| SearchError::Json {
                what: "its state",
                source,
            })?,
        };
        let plan = task
            .plan
            .clone()
            .unwrap_or_else(|| first_plan(spec, now_ms));
        let cut = Cut {
            why: format!("the planner could not go on: {why}"),
            reason: FailureReason::Unavailable,
        };
        let over = match self.apis.get(&request.engine) {
            Some(api) => Over::Failed(cut.failure(format!(
                "the search API {} gave no answer: {}",
                api.name(),
                cut.why
            ))),
            None => searching.close(Some(&cut)),
        };
        self.close(spec, request, plan, over, now_ms).await
    }

    /// What the result page `end` brought.
    async fn page(&self, engine: &Engine, end: &ChildEnd) -> Result<Page, SearchError> {
        if end.status != Ended::Success {
            return end
                .error
                .clone()
                .map(Page::Failed)
                .ok_or(SearchError::End(end.task_id));
        }
        let made = end
            .artifacts
            .iter()
            .find(|artifact| artifact.format == self.selected);
        let Some(artifact) = made else {
            return Ok(Page::Collected(Vec::new(), Form::new()));
        };
        let read: SelectedValues =
            child_files::read(self.files.as_ref(), &artifact.storage_key, &self.selected).await?;
        Ok(Page::Collected(
            engine.hits(&read.values),
            engine.form(&read.values),
        ))
    }

    /// The child `id` of the search `task` that reads its result page at `page`, made at `now_ms`,
    /// its address written one way.
    fn child(
        &self,
        task: &TaskSnapshot,
        engine: &Engine,
        id: TaskId,
        page: &str,
        now_ms: u64,
    ) -> Result<TaskSpec, SearchError> {
        let url = normalize(page, self.allow_private, self.cleaner.as_ref())
            .map_err(|_| SearchError::Address(page.to_owned()))?
            .url;
        let asked = Child {
            url: &url,
            formats: vec![self.selected.clone()],
            selectors: engine.selectors(),
        };
        let deadline_at_ms = now_ms + self.scrape_deadline_ms;
        child(
            &task.spec,
            task.traffic_bytes,
            id,
            asked,
            now_ms,
            deadline_at_ms,
        )
        .map_err(|_| SearchError::Address(url.clone()))
    }

    /// The search `spec` asked of the search API `api`.
    async fn asked(
        &self,
        spec: &TaskSpec,
        request: &SearchSpec,
        api: &dyn SearchApi,
        plan: Plan,
    ) -> Result<Turned, SearchError> {
        let left = spec.deadline_at_ms.saturating_sub(self.clock.now_ms());
        let answered = tokio::time::timeout(
            Duration::from_millis(left),
            api.search(&request.query, &spec.country, request.limit),
        )
        .await;
        let over = match answered {
            Ok(Ok(hits)) => {
                let mut listed = std::collections::HashSet::new();
                let results: Vec<Hit> = hits
                    .into_iter()
                    .filter(|hit| listed.insert(hit.url.clone()))
                    .take(request.limit as usize)
                    .collect();
                Over::List {
                    words: format!("{} results", results.len()),
                    results,
                }
            }
            Ok(Err(err)) => Over::Failed(Failure::new(
                FailureReason::Unavailable,
                format!("the search API {} failed: {}", api.name(), chain(&err)),
            )),
            Err(_) => Over::Failed(
                Failure::new(
                    FailureReason::Timeout,
                    format!(
                        "the search API {} did not answer within its task's time",
                        api.name()
                    ),
                )
                .waiting_on(WaitedOn::Planner),
            ),
        };
        let now_ms = self.clock.now_ms();
        self.close(spec, request, plan, over, now_ms)
            .await
            .map(Turned::from)
    }

    /// Closes the search that is `over`: its result, and its plan with its closing words its last
    /// note.
    async fn close(
        &self,
        spec: &TaskSpec,
        request: &SearchSpec,
        mut plan: Plan,
        over: Over,
        now_ms: u64,
    ) -> Result<Closed, SearchError> {
        let (result, words) = match over {
            Over::List { results, words } => {
                let list = SearchList {
                    query: request.query.clone(),
                    engine: request.engine.clone(),
                    results,
                };
                let body = serde_json::to_vec(&list).map_err(|source| SearchError::Json {
                    what: "its list",
                    source,
                })?;
                let artifact = child_files::store(self.files.as_ref(), spec.id, &SEARCH, body)
                    .await
                    .map_err(SearchError::Store)?;
                let done = TaskResult::Success {
                    task_id: spec.id,
                    total_ms: now_ms.saturating_sub(spec.created_at_ms),
                    artifacts: vec![artifact],
                    scraper: None,
                    pages: Vec::new(),
                    not_made: Vec::new(),
                };
                (done, words)
            }
            Over::Failed(failure) => {
                let words = failure.message.clone();
                (
                    decide::failed(spec, failure, TaskEnd::Closed, now_ms),
                    words,
                )
            }
        };
        plan.notes.push(words);
        Ok(Closed { plan, result })
    }
}

/// The search's own fields.
fn request(spec: &TaskSpec) -> Result<&SearchSpec, SearchError> {
    match &spec.type_spec {
        TaskTypeSpec::Search(request) => Ok(request),
        _ => Err(SearchError::Kind),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/search/mod.rs"]
mod tests;
