//! The standard scraper engines, and the contract between them and the shared runtime.

pub(crate) mod cdp;
mod drive;
/// An engine with its equipment, for this crate's tests, as nr-testing gives it to others.
#[cfg(test)]
#[path = "../../tests/support/engine/equipped.rs"]
pub mod equipped;
pub mod heavy;
pub mod light;
pub mod live;
mod local_storage;
mod page;
mod ready;
pub(crate) mod requests;
pub(crate) mod sheets;

use std::sync::Arc;

use crate::actions::{Acting, Solvers};
use crate::interfaces::{FetchContext, ScrapeError};
use crate::judge::Judge;
use async_trait::async_trait;
use nr_shared::machine::Capacity;
use nr_shared::model::WarmKey;
use nr_shared::producer::Declaration;
use nr_shared::registry::Changes;

pub use page::{FetchedPage, OutputFile, Release, whole};
#[cfg(test)]
pub use requests::resources::MemoryBodies;
pub use requests::resources::{BodyStorage, ResourceStore};
pub use sheets::Sheet;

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
    pub store: Arc<ResourceStore>,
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

    /// Its tool is there to serve: the connection to it up, or made once now. Asked at each of
    /// the registry's beats; while it fails, the scraper is not registered and takes no steps. An
    /// engine with nothing apart from its process to reach is always there.
    ///
    /// # Errors
    /// Why its tool cannot be reached.
    async fn reach(&self) -> Result<(), ScrapeError> {
        Ok(())
    }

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
