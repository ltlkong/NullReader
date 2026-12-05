//! The standard scraper engines, and the contract between them and the shared runtime.

pub(crate) mod cdp;
mod drive;
/// An engine with its equipment, for this crate's tests, as nr-testing gives it to others.
#[cfg(test)]
#[path = "../../tests/support/engine/equipped.rs"]
pub mod equipped;
pub mod heavy;
mod hints;
pub mod light;
pub mod live;
mod local_storage;
mod page;
mod ready;
pub(crate) mod requests;

use std::sync::Arc;

use crate::actions::{Acting, Solvers};
use crate::interfaces::{FetchContext, ScrapeError};
use crate::judge::Judge;
use async_trait::async_trait;
use nr_shared::machine::Capacity;
use nr_shared::model::WarmKey;
use nr_shared::producer::Declaration;
use nr_shared::registry::Changes;

pub use page::{FetchedPage, OutputFile, Release};
#[cfg(test)]
pub use requests::resources::MemoryBodies;
pub use requests::resources::{BodyStorage, ResourceStore};

/// What an engine judges, acts and keeps by, given with each step by the runtime
/// ([`ScrapeEngine::fetch`]), the same for every step it runs.
#[derive(Debug, Clone)]
pub struct Equipment {
    /// The judge (its seed set and limits) its documents are judged by.
    pub judge: Judge,
    /// The action programs (kept up to date in place) and the engine's own solver units
    /// ([`ScrapeEngine::solvers`]) its pages are acted on with.
    pub acting: Acting,
    /// The resource store (`requests::resources`) its pages are given scripts and styles from and
    /// keep them to.
    pub store: Option<Arc<ResourceStore>>,
}

/// One way of fetching a page.
#[async_trait]
pub trait ScrapeEngine: Send + Sync + 'static {
    /// Its class, what it accepts, the kinds of reply it may output ([`crate::content`]) and what
    /// it outputs.
    fn declaration(&self) -> Declaration;

    /// Steps handled at once by one process.
    fn concurrency(&self) -> Capacity;

    /// The solver units its pages are acted on with.
    fn solvers(&self) -> Solvers {
        Solvers::none()
    }

    /// Called once at startup, in the background.
    async fn warm_up(&self) {}

    /// The warm states this instance holds, each an origin through an exit, in a fixed order.
    fn warm(&self) -> Vec<WarmKey> {
        Vec::new()
    }

    /// Told whenever what [`Self::warm`] lists may have changed, so the registry hears it at once.
    fn warm_changes(&self) -> Changes {
        Changes::default()
    }

    /// Called once after picking stopped and in-flight steps finished.
    async fn shutdown(&self) {}

    /// Fetch `ctx.job.url`, applying the session bundle and proxy if given, judging, acting and
    /// keeping by `equipment`.
    async fn fetch(
        &self,
        ctx: &FetchContext,
        equipment: &Equipment,
    ) -> Result<FetchedPage, ScrapeError>;
}
