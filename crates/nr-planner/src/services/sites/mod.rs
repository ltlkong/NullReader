//! Site actions: actions stored for an address pattern, run by requests that send none.

mod seed;

use std::sync::Arc;

use arc_swap::ArcSwap;
use nr_shared::model::{Action, Plan, SiteActions, TaskSpec};
use nr_shared::seed::{self as seeds, HeldSet, SeedStore, Take};
use regex::Regex;
use serde::Deserialize;

pub(crate) use self::seed::PlannerSeed;

/// Site actions as written.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Written {
    /// Unique across the sets.
    pub id: String,
    /// A pattern (a regular expression) the task's address matches.
    pub site: String,
    pub steps: Vec<Action>,
}

/// Site actions checked and ready to match.
#[derive(Debug)]
struct Ready {
    site: Regex,
    actions: SiteActions,
}

/// The planner's seed checked: its site actions, in their order.
#[derive(Debug, Default)]
pub(crate) struct Sites(Vec<Ready>);

impl Sites {
    pub(crate) fn new(written: Vec<Written>) -> Result<Sites, String> {
        let mut ready: Vec<Ready> = Vec::with_capacity(written.len());
        for Written { id, site, steps } in written {
            if ready.iter().any(|r| r.actions.id == id) {
                return Err(format!("site actions {id:?} are written twice"));
            }
            let site = Regex::new(&site)
                .map_err(|e| format!("site actions {id:?}: its `site` is no pattern: {e}"))?;
            checked(&steps).map_err(|why| format!("site actions {id:?}: {why}"))?;
            ready.push(Ready {
                site,
                actions: SiteActions { id, steps },
            });
        }
        Ok(Sites(ready))
    }

    /// How many site actions it holds.
    pub(crate) fn len(&self) -> usize {
        self.0.len()
    }

    /// The site actions stored for the address `url`: the first, in their order, whose `site` it
    /// matches.
    pub(crate) fn find(&self, url: &str) -> Option<&SiteActions> {
        self.0
            .iter()
            .find(|r| r.site.is_match(url))
            .map(|r| &r.actions)
    }

    /// The site actions the task `spec` runs.
    pub(crate) fn for_task(&self, spec: &TaskSpec, planned: Option<&Plan>) -> Option<SiteActions> {
        match planned {
            Some(plan) => plan.site_actions.clone(),
            None if spec.actions.is_empty() => self.find(&spec.url).cloned(),
            None => None,
        }
    }
}

/// Seeded steps: at least one, each well formed ([`Action::check`]), no `wait` and no `capture`.
fn checked(steps: &[Action]) -> Result<(), String> {
    if steps.is_empty() {
        return Err("at least one step is written".into());
    }
    for (i, step) in steps.iter().enumerate() {
        if matches!(step, Action::Wait { .. }) {
            return Err(format!(
                "step {i}: a seeded step does not wait a fixed time (wait_for an element instead)"
            ));
        }
        if matches!(step, Action::Capture { .. }) {
            return Err(format!(
                "step {i}: a seeded step takes no snapshot (only a request's selectors read one)"
            ));
        }
        step.check().map_err(|why| format!("step {i}: {why}"))?;
    }
    Ok(())
}

/// The site actions the planner gives by.
#[derive(Debug, Clone)]
pub(crate) struct HeldSites(Arc<ArcSwap<Sites>>);

impl HeldSites {
    /// The site actions stored now, and the taker that replaces them whenever the kind changes (one
    /// of the process's seed takers, [`nr_shared::seed::follow`]).
    pub(crate) async fn hold<S: SeedStore>(store: S) -> anyhow::Result<(Self, Box<dyn Take>)> {
        let (sites, version) = seeds::load::<PlannerSeed>(&store).await?;
        tracing::info!(sites = sites.len(), ?version, "site actions loaded");
        let held = Self::new(sites);
        let into = held.clone();
        let taker =
            HeldSet::<PlannerSeed, S>::new(store, version, move |sites| into.replace(sites));
        Ok((held, Box::new(taker)))
    }

    /// Giving by `sites`.
    pub(crate) fn new(sites: Sites) -> Self {
        Self(Arc::new(ArcSwap::from_pointee(sites)))
    }

    /// Give by `sites` from now on.
    pub(crate) fn replace(&self, sites: Sites) {
        self.0.store(Arc::new(sites));
    }

    /// The site actions now.
    pub(crate) fn sites(&self) -> Arc<Sites> {
        self.0.load_full()
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/sites/mod.rs"]
mod tests;
