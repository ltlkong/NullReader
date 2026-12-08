//! An engine with what the runtime gives it with each step ([`Equipment`]), for tests that drive an
//! engine themselves.

use std::ops::Deref;
use std::sync::Arc;

use nr_scraper::actions::{Acting, Programs};
use nr_scraper::engine::{Equipment, FetchedPage, ResourceStore, ScrapeEngine};
use nr_scraper::interfaces::{FetchContext, ScrapeError};
use nr_scraper::judge::Judge;

/// `engine` and its equipment; it reads as the engine otherwise.
pub struct Equipped<E> {
    /// The engine.
    pub engine: E,
    /// What it is given with each step.
    pub equipment: Equipment,
}

impl<E: ScrapeEngine> Equipped<E> {
    /// `engine` judging by `judge`, acting by `programs` and its own solver units, with a resource
    /// store of its own in memory, empty ([`store`]).
    pub fn new(engine: E, judge: Judge, programs: Programs) -> Self {
        let acting = Acting::new(programs, engine.solvers());
        Self {
            engine,
            equipment: Equipment {
                judge,
                acting,
                store: store(),
            },
        }
    }

    /// The step `ctx` fetched with the equipment.
    ///
    /// # Errors
    /// The engine's failure of the step.
    pub async fn fetch(&self, ctx: &FetchContext) -> Result<FetchedPage, ScrapeError> {
        self.engine.fetch(ctx, &self.equipment).await
    }
}

/// An empty resource store in memory, on a clock that moves with tokio's.
pub fn store() -> Arc<ResourceStore> {
    Arc::new(ResourceStore::new(
        Arc::new(nr_testing::resources::MemoryResourceHeadStore::default()),
        Arc::new(super::MemoryBodies::default()),
        64 << 20,
        nr_shared::time::Clock::simulated(1_800_000_000_000),
    ))
}

impl<E> std::fmt::Debug for Equipped<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Equipped")
            .field("equipment", &self.equipment)
            .finish_non_exhaustive()
    }
}

impl<E> Deref for Equipped<E> {
    type Target = E;

    fn deref(&self) -> &E {
        &self.engine
    }
}
