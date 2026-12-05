//! An engine with what the runtime gives it with each step ([`Equipment`]), for tests that drive an
//! engine themselves.

use std::ops::Deref;

use nr_scraper::actions::{Acting, Programs};
use nr_scraper::engine::{Equipment, FetchedPage, ScrapeEngine};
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
    /// `engine` judging by `judge`, acting by `programs` and its own solver units, keeping nothing
    /// in a resource store.
    pub fn new(engine: E, judge: Judge, programs: Programs) -> Self {
        let acting = Acting::new(programs, engine.solvers());
        Self {
            engine,
            equipment: Equipment {
                judge,
                acting,
                store: None,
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
