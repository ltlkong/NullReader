//! Site actions: actions stored for an address pattern, run by requests that send none.

mod seed;

use nr_shared::model::{Action, Plan, Seeded, SiteActions, TaskSpec};
use nr_shared::seed::Held;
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
            Action::check_seeded(&steps, Seeded::Site)
                .map_err(|why| format!("site actions {id:?}: {why}"))?;
            ready.push(Ready {
                site,
                actions: SiteActions { id, steps },
            });
        }
        Ok(Sites(ready))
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
            None if spec.actions.is_empty() => {
                spec.url.as_deref().and_then(|url| self.find(url)).cloned()
            }
            None => None,
        }
    }
}

/// The site actions the planner gives by.
pub(crate) type HeldSites = Held<PlannerSeed>;

#[cfg(test)]
#[path = "../../../tests/unit/services/sites/mod.rs"]
mod tests;
