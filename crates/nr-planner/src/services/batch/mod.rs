//! The batch module: a batch scrape's turns, a child of each address its request lists, all made at
//! its first turn, and its close once every child ended (or at its deadline, its traffic, or a cut).

/// A batch's request and the batch module, for the batch module's tests and the intake's.
#[cfg(test)]
#[path = "../../../tests/support/services/batch/mod.rs"]
pub(crate) mod sample;

use async_trait::async_trait;
use nr_shared::model::{
    BatchPage, BatchSpec, CountryChoice, Ended, TaskResult, TaskSpec, TaskTypeSpec,
};
use nr_shared::tasks::TaskSnapshot;
use url::Url;

use crate::services::parent::{
    Child, Closed, Cut, Delivered, Making, ParentError, ParentTurns, Turn, Turned,
};
use crate::services::requests::Countries;

/// Plans batches' children: what it reads by, held for every turn.
#[derive(Clone, Debug)]
pub(crate) struct BatchService {
    /// What every child is made by.
    making: Making,
    /// What a child's country is chosen by, as a scrape's.
    countries: Countries,
}

impl BatchService {
    /// The batch module, its children made by `making`, their countries chosen by `countries`.
    pub(crate) fn new(making: Making, countries: Countries) -> Self {
        Self { making, countries }
    }

    /// The children of the batch `spec` of `request`, one per address, in its order, asked for the
    /// batch's formats, actions and selectors at its address as cleaned when the request was
    /// taken, in the batch's country when its request named one, else in the one its own address
    /// shows, as a scrape's is chosen.
    async fn children<'a>(
        &self,
        spec: &'a TaskSpec,
        request: &'a BatchSpec,
    ) -> Result<Vec<Child<'a>>, ParentError> {
        let named = (spec.country_chosen == CountryChoice::Named).then_some(spec.country);
        let mut children = Vec::with_capacity(request.urls.len());
        for address in &request.urls {
            let url =
                Url::parse(&address.url).map_err(|_| ParentError::Address(address.url.clone()))?;
            let (country, country_chosen) = self
                .countries
                .choose(&address.origin, &url, named)
                .await
                .map_err(ParentError::Seeds)?;
            children.push(Child {
                id: self.making.new_id(),
                url: &address.url,
                origin: &address.origin,
                original_url: &address.sent,
                formats: spec.formats.clone(),
                actions: spec.actions.clone(),
                selectors: spec.selectors.clone(),
                country,
                country_chosen,
            });
        }
        Ok(children)
    }
}

#[async_trait]
impl ParentTurns for BatchService {
    /// Its first turn makes a child of each address; each after takes its children's ends, and the
    /// last closes it.
    async fn turn(&self, task: &TaskSnapshot, now_ms: u64) -> Result<Turned, ParentError> {
        let (mut turn, kept) = Turn::begin::<Vec<BatchPage>>(task, now_ms)?;
        let spec = turn.spec();
        let request = request(spec)?;
        let cut = turn.cut();
        let mut pages = match kept {
            Some(pages) => pages,
            None if cut.is_none() => {
                let asks = self.children(spec, request).await?;
                let children = turn.make(&self.making, asks);
                let pages: Vec<BatchPage> = children
                    .iter()
                    .map(|child| BatchPage {
                        task_id: child.id,
                        result: None,
                    })
                    .collect();
                return turn.goes(&pages, children, None);
            }
            None => Vec::new(),
        };
        for end in &task.child_ends {
            let open = pages
                .iter_mut()
                .find(|page| page.task_id == end.task_id && page.result.is_none());
            if let Some(page) = open {
                page.result = Some(end.result().ok_or(ParentError::End {
                    task: end.task_id,
                    what: "failed, with no failure or no why it ended",
                })?);
            }
        }
        if cut.is_some() || pages.iter().all(|page| page.result.is_some()) {
            return close(turn, request, pages, cut.as_ref()).map(Turned::Close);
        }
        turn.goes(&pages, Vec::new(), None)
    }

    async fn cut(
        &self,
        task: &TaskSnapshot,
        cut: &Cut,
        now_ms: u64,
    ) -> Result<Closed, ParentError> {
        let (turn, kept) = Turn::begin::<Vec<BatchPage>>(task, now_ms)?;
        let request = request(turn.spec())?;
        close(turn, request, kept.unwrap_or_default(), Some(cut))
    }
}

/// Closes the batch of `request` with its `pages`, `cut` when it reached its deadline, spent its
/// traffic or could not go on: SUCCESS when a page was collected, else FAILED with its first
/// address's failure (or the cut's, that page still open), each with every address's page.
fn close(
    turn: Turn<'_>,
    request: &BatchSpec,
    pages: Vec<BatchPage>,
    cut: Option<&Cut>,
) -> Result<Closed, ParentError> {
    let ended = |status| {
        pages
            .iter()
            .filter(|page| page.result.as_ref().map(TaskResult::status) == Some(status))
            .count()
    };
    let (collected, failed) = (ended(Ended::Success), ended(Ended::Failed));
    let mut words = format!("{collected} pages collected, {failed} failed");
    if let Some(cut) = cut {
        let out = request.urls.len() - collected - failed;
        words.push_str(&format!("; stopped: {}, {out} pages still out", cut.why));
    }
    if collected > 0 {
        return Ok(turn.delivers(Delivered::Results(pages), words));
    }
    let first = pages
        .first()
        .and_then(|page| page.result.as_ref())
        .and_then(TaskResult::failure);
    let failure = match (first, cut) {
        (Some((failure, _)), _) => failure.said_after(NOT_COLLECTED),
        (None, Some(cut)) => cut.failure(NOT_COLLECTED),
        (None, None) => return Err(ParentError::Open),
    };
    Ok(turn.fails_listing(failure, pages, words))
}

/// What a batch that collected no page says before why.
const NOT_COLLECTED: &str = "no page was collected";

/// The batch's own fields.
fn request(spec: &TaskSpec) -> Result<&BatchSpec, ParentError> {
    match &spec.type_spec {
        TaskTypeSpec::Batch(request) => Ok(request),
        _ => Err(ParentError::Kind),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/batch/mod.rs"]
mod tests;
