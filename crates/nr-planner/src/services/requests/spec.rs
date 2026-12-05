//! Building the pipeline's [`TaskSpec`] from a validated request.

use nr_shared::model::{TaskId, TaskSpec};

use super::country;
use crate::config::Deadlines;
use crate::helpers::validation::ValidRequest;
use crate::services::parent;

/// Pure so it can be tested without a clock: `now_ms` is passed in.
pub(super) fn build(
    id: TaskId,
    req: ValidRequest,
    now_ms: u64,
    deadlines: &Deadlines,
    instance: &str,
    serves: impl Fn(&str) -> bool,
    default_country: &str,
) -> TaskSpec {
    let (country, chosen) = country::choose(&req.url, req.country, serves, default_country);
    let traffic_limit_bytes = parent::traffic_limit(&req.type_spec);
    let deadline_at_ms = now_ms + deadlines.of(req.type_spec.task_type());
    TaskSpec {
        id,
        type_spec: req.type_spec,
        parent: None,
        url: req.url.url,
        original_url: req.original_url,
        origin: req.url.origin,
        formats: req.formats,
        country,
        country_chosen: chosen,
        actions: req.actions,
        selectors: req.selectors,
        deadline_at_ms,
        traffic_limit_bytes,
        created_at_ms: now_ms,
        reply_to: req.sync.then(|| instance.to_string()),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/requests/spec.rs"]
mod tests;
