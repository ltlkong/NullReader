//! The search module: a search's turns, built like a map.

pub(crate) mod apis;
pub(crate) mod engines;
/// A search API stand-in, a search's request and its result page's end, for the search module's
/// tests and the requests'.
#[cfg(test)]
#[path = "../../../tests/support/services/search/mod.rs"]
pub(crate) mod sample;
mod searching;

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;
use nr_shared::error::chain;
use nr_shared::model::{
    ChildEnd, Ended, Failure, FailureReason, Format, FormatSpec, SearchSpec, TaskSpec,
    TaskTypeSpec, WaitedOn,
};
use nr_shared::tasks::TaskSnapshot;
use serde::{Deserialize, Serialize};

use self::apis::{Hit, SearchApi, SearchApis};
use self::engines::{Engine, Form, Next};
use self::searching::{Page, Results, Searching};
use crate::services::parent::files::{self, Files};
use crate::services::parent::{
    Child, Closed, Cut, Delivered, Making, Over, ParentError, ParentTurns, Turn, Turned,
};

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

/// Plans searches' children: what it reads and writes by, held for every turn.
#[derive(Clone)]
pub(crate) struct SearchService {
    /// Where the result pages' values are read and the list written.
    files: Arc<dyn Files>,
    /// What every result page is made by, its address written by.
    making: Making,
    /// The format a result page is asked for and read by (`planner.formats.selected`).
    selected: Format,
    /// The third parties' search APIs.
    apis: SearchApis,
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
    /// The search module, reading and writing in `files`, its result pages made by `making`, asked
    /// and read by the format `planner.formats.selected` names, with the search APIs `apis`.
    pub(crate) fn new(
        files: Arc<dyn Files>,
        making: Making,
        selected: Format,
        apis: SearchApis,
    ) -> Self {
        Self {
            files,
            making,
            selected,
            apis,
        }
    }

    /// What the result page `end` brought.
    async fn page(&self, engine: &Engine, end: &ChildEnd) -> Result<Page, ParentError> {
        if end.status != Ended::Success {
            return end.error.clone().map(Page::Failed).ok_or(ParentError::End {
                task: end.task_id,
                what: "failed, with no failure",
            });
        }
        let made = end
            .artifacts
            .iter()
            .find(|artifact| artifact.format == self.selected);
        let Some(artifact) = made else {
            return Ok(Page::Collected(Vec::new(), Form::new()));
        };
        let read: SelectedValues =
            files::read(self.files.as_ref(), &artifact.storage_key, &self.selected).await?;
        Ok(Page::Collected(
            engine.hits(&read.values),
            engine.form(&read.values),
        ))
    }

    /// The search `spec` of `request` asked of the search API `api`, bounded by its deadline.
    async fn asked(
        &self,
        spec: &TaskSpec,
        request: &SearchSpec,
        api: &dyn SearchApi,
    ) -> Over<Results> {
        let answered = tokio::select! {
            answered = api.search(&request.query, spec.country, request.limit) => Some(answered),
            () = self.making.sleep_until_ms(spec.deadline_at_ms) => None,
        };
        match answered {
            Some(Ok(hits)) => {
                let mut results = Results::default();
                results.add(hits, request.limit);
                Over::Delivered {
                    words: format!("{} results", results.len()),
                    delivered: results,
                }
            }
            Some(Err(err)) => Over::Failed(Failure::new(
                FailureReason::Unavailable,
                format!("the search API {} failed: {}", api.name(), chain(&err)),
            )),
            None => Over::Failed(unanswered(api)),
        }
    }

    /// Closes the search of `request` that is `over`: its list stored, or its failure.
    async fn close(
        &self,
        turn: Turn<'_>,
        request: &SearchSpec,
        over: Over<Results>,
    ) -> Result<Closed, ParentError> {
        let (results, words) = match over {
            Over::Delivered { delivered, words } => (delivered, words),
            Over::Failed(failure) => return Ok(turn.fails(failure)),
        };
        let list = SearchList {
            query: request.query.clone(),
            engine: request.engine.clone(),
            results: results.into_hits(),
        };
        let body = serde_json::to_vec(&list).map_err(|source| ParentError::Json {
            what: "its list",
            source,
        })?;
        let artifact = files::store(self.files.as_ref(), turn.spec().id, &SEARCH, body)
            .await
            .map_err(ParentError::Store)?;
        Ok(turn.delivers(Delivered::List(artifact), words))
    }
}

#[async_trait]
impl ParentTurns for SearchService {
    async fn turn(&self, task: &TaskSnapshot, now_ms: u64) -> Result<Turned, ParentError> {
        let (mut turn, kept) = Turn::begin::<Searching>(task, now_ms)?;
        let spec = turn.spec();
        let request = request(spec)?;
        let cut = turn.cut();
        let first = kept.is_none();
        if first && let Some(api) = self.apis.get(&request.engine) {
            // Its time ran out before it was picked: the API is not asked.
            let over = if cut.is_some() {
                Over::Failed(unanswered(api.as_ref()))
            } else {
                let over = self.asked(spec, request, api.as_ref()).await;
                turn.now_ms = self.making.now_ms();
                over
            };
            return self.close(turn, request, over).await.map(Turned::Close);
        }
        let mut searching = kept.unwrap_or_default();
        let engine = engines::named(&request.engine).ok_or(ParentError::Kind)?;
        let mut next = (first && cut.is_none()).then(|| Next {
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
            let over = searching.close(cut.as_ref());
            return self.close(turn, request, over).await.map(Turned::Close);
        }
        let mut children = Vec::new();
        if let Some(next) = next {
            let found = self
                .making
                .writing()
                .of(&next.url)
                .ok_or_else(|| ParentError::Address(next.url.clone()))?;
            let id = self.making.new_id();
            let ask = Child::of(
                spec,
                id,
                &found.addr,
                vec![self.selected.clone()],
                engine.selectors(),
            );
            children = turn.make(&self.making, vec![ask]);
            searching.ask(id, next.offset);
        }
        turn.goes(&searching, children, None)
    }

    async fn cut(
        &self,
        task: &TaskSnapshot,
        cut: &Cut,
        now_ms: u64,
    ) -> Result<Closed, ParentError> {
        let (turn, kept) = Turn::begin::<Searching>(task, now_ms)?;
        let request = request(turn.spec())?;
        let over = match self.apis.get(&request.engine) {
            Some(api) => {
                Over::Failed(cut.failure(&format!("the search API {} gave no answer", api.name())))
            }
            None => kept.unwrap_or_default().close(Some(cut)),
        };
        self.close(turn, request, over).await
    }
}

/// A search's failure when its task's time ran out before the search API `api` answered.
fn unanswered(api: &dyn SearchApi) -> Failure {
    Failure::new(
        FailureReason::Timeout,
        format!(
            "the search API {} did not answer within its task's time",
            api.name()
        ),
    )
    .waiting_on(WaitedOn::Planner)
}

/// The search's own fields.
fn request(spec: &TaskSpec) -> Result<&SearchSpec, ParentError> {
    match &spec.type_spec {
        TaskTypeSpec::Search(request) => Ok(request),
        _ => Err(ParentError::Kind),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/search/mod.rs"]
mod tests;
