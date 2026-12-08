//! Building the pipeline's [`TaskSpec`] from a checked request, the one way every task the planner
//! takes is made: a request with an address, or a parse of an uploaded file, which has none.

use nr_shared::model::{
    Action, Country, CountryChoice, Format, Selectors, TaskId, TaskSpec, TaskTypeSpec,
};
use nr_shared::site::NormalizedUrl;

use super::country;
use crate::helpers::validation::{Limits, ValidRequest};
use crate::services::parent;

/// What a task is made of, as its request asked it: all of its spec but what the planner gives it
/// as it makes it (its id, times, reply channel and traffic).
#[derive(Debug, Clone)]
pub(super) struct Asked {
    /// What the task is.
    pub type_spec: TaskTypeSpec,
    /// Its address, as cleaned and as sent; none for an uploaded file's parse.
    pub address: Option<(NormalizedUrl, String)>,
    pub formats: Vec<Format>,
    pub sync: bool,
    /// The country its request named.
    pub country: Option<Country>,
    pub actions: Vec<Action>,
    pub selectors: Selectors,
    /// The time its request gives it, checked; none: the time its type is given.
    pub timeout_ms: Option<u64>,
    /// The oldest stored page its request takes, checked; none: the deployment's.
    pub max_age_ms: Option<u64>,
}

impl From<ValidRequest> for Asked {
    fn from(req: ValidRequest) -> Self {
        Self {
            type_spec: req.type_spec,
            address: Some((req.url, req.original_url)),
            formats: req.formats,
            sync: req.sync,
            country: req.country,
            actions: req.actions,
            selectors: req.selectors,
            timeout_ms: req.timeout_ms,
            max_age_ms: req.max_age_ms,
        }
    }
}

/// Pure so it can be tested without a clock: `now_ms` is passed in. Its deadline is `now_ms` plus
/// the time its request gives it, else the time its type is given (`limits`). A scrape takes a
/// stored page as old as its request names, else as the deployment's default; any other task takes
/// none. Its country is chosen by its
/// address and the countries `serves` (see [`country::choose`]); a task with no address has
/// `default_country`, which nothing of it reads.
pub(super) fn build(
    id: TaskId,
    asked: impl Into<Asked>,
    now_ms: u64,
    limits: &Limits,
    instance: &str,
    serves: impl Fn(Country) -> bool,
    default_country: Country,
) -> TaskSpec {
    let asked = asked.into();
    let (country, chosen) = match &asked.address {
        Some((url, _)) => {
            country::choose(&url.host, &url.path, asked.country, serves, default_country)
        }
        None => (default_country, CountryChoice::Default),
    };
    let traffic_limit_bytes = parent::traffic_limit(&asked.type_spec);
    let given_ms = asked
        .timeout_ms
        .unwrap_or_else(|| limits.deadlines.of(asked.type_spec.task_type()));
    let max_age_ms = match asked.type_spec {
        TaskTypeSpec::Scrape => asked.max_age_ms.unwrap_or(limits.default_max_age_ms),
        _ => 0,
    };
    let (url, original_url, origin) = match asked.address {
        Some((url, original)) => (Some(url.url), Some(original), Some(url.origin)),
        None => (None, None, None),
    };
    TaskSpec {
        id,
        type_spec: asked.type_spec,
        parent: None,
        url,
        original_url,
        origin,
        formats: asked.formats,
        country,
        country_chosen: chosen,
        actions: asked.actions,
        selectors: asked.selectors,
        deadline_at_ms: now_ms + given_ms,
        traffic_limit_bytes,
        created_at_ms: now_ms,
        reply_to: asked.sync.then(|| instance.to_string()),
        max_age_ms,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/requests/spec.rs"]
mod tests;
