//! Turning a chosen route into the step that sets it.

use nr_shared::model::{ProxyRef, ScraperKind, Step, StepId, TaskId};
use nr_shared::producer::Assignment;
use nr_shared::proxy_pool::choice::{self as proxies, ProxyCandidate};

use crate::services::choice::{Chosen, Exit};

pub(super) struct Inputs<'a> {
    pub task_id: TaskId,
    pub seeds: &'a [ProxyCandidate],
    /// Who makes each requested format on each candidate kind
    /// ([`nr_shared::producer::matching::assign`]).
    pub work: &'a [(ScraperKind, Assignment)],
    /// The time each step is given.
    pub timeout_ms: u64,
    /// A step may be late ([`Chosen::late_after_ms`]).
    pub timed: bool,
}

/// The step `id` that sets `chosen`.
pub(super) fn step(chosen: &Chosen, id: StepId, inputs: &Inputs<'_>) -> Step {
    let proxy = chosen.exit.as_ref().map(|exit| match exit {
        Exit::Seed(seed) => seed.bind(&proxies::token(inputs.task_id, id), 0).proxy,
        Exit::Kept(binding) => as_now(binding.proxy.clone(), inputs.seeds),
    });
    Step {
        id,
        scraper: chosen.scraper.clone(),
        class: chosen.class,
        proxy,
        route: chosen.route.clone(),
        capture_session: chosen.capture_session,
        timeout_ms: inputs.timeout_ms,
        late_after_ms: chosen.late_after_ms.filter(|_| inputs.timed),
        offered_at_ms: 0,
        work: inputs
            .work
            .iter()
            .find(|(kind, _)| *kind == chosen.scraper)
            .map_or_default(|(_, work)| work.clone()),
    }
}

/// The kept exit `proxy` through its address, as its seed is now.
fn as_now(proxy: ProxyRef, seeds: &[ProxyCandidate]) -> ProxyRef {
    match seeds.iter().find(|c| c.id() == proxy.id) {
        Some(seed) => seed.state.exit_through(proxy.url),
        None => proxy,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/planning/build.rs"]
mod tests;
