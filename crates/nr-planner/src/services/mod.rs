//! The planner's services: `requests`, the intake, planning, route `choice`, site actions,
//! templates, and the parents (`parent`, `site_walk`, `search`, `batch`).

pub(crate) mod addresses;
pub(crate) mod batch;
pub(crate) mod choice;
pub(crate) mod intake;
pub(crate) mod parent;
pub(crate) mod planning;
pub(crate) mod requests;
pub(crate) mod search;
pub(crate) mod site_walk;
pub(crate) mod sites;
pub(crate) mod templates;

#[cfg(test)]
#[path = "../../tests/live/services/mod.rs"]
mod live;

use std::sync::Arc;

use nr_shared::registry::Directory;
use nr_shared::sessions::SessionStore;
use nr_shared::tasks::Tasks;
use nr_shared::time::Clock;

/// The shared stores the services need.
#[derive(Clone)]
pub(crate) struct Infra {
    /// Where the session pool is kept.
    pub sessions: Arc<dyn SessionStore>,
    /// The registry as this process holds it.
    pub directory: Directory,
    /// Task management: the steps waiting for each kind.
    pub tasks: Tasks,
    /// What the planner reads the time by.
    pub clock: Clock,
}

impl std::fmt::Debug for Infra {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Infra")
            .field("directory", &self.directory)
            .field("tasks", &self.tasks)
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}
