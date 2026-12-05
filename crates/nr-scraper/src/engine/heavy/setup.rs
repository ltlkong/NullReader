//! The standard heavy engine's own setup of a new page ([`crate::interfaces::tool::PageSetup`]).

use crate::interfaces::tool::{NewPage, PageSetup};
use crate::interfaces::{FetchContext, ScrapeError};
use async_trait::async_trait;

/// The standard engine's own setup: nothing.
pub(super) struct NoSetup;

#[async_trait]
impl<P: NewPage> PageSetup<P> for NoSetup {
    async fn set_up(&self, _: &mut P, _: &FetchContext) -> Result<(), ScrapeError> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/heavy/setup.rs"]
mod tests;
