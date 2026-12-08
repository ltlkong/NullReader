//! The heavy engine's extension point for a new page.

use async_trait::async_trait;

use crate::interfaces::{FetchContext, ScrapeError};

/// A position a page's geolocation API reports, in degrees, and how exact it claims to be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geolocation {
    /// Degrees north (negative: south).
    pub latitude: f64,
    /// Degrees east (negative: west).
    pub longitude: f64,
    /// Metres.
    pub accuracy: f64,
}

/// A browser's new page as a setup is given it: what may be set on it before it navigates.
#[async_trait]
pub trait NewPage: Send {
    /// Report `zone` (IANA) as the time zone of the page's documents.
    async fn set_timezone(&mut self, zone: &str) -> Result<(), ScrapeError>;

    /// Report `position` to the page's geolocation API, the permission to read it granted to every
    /// origin of the page's context.
    async fn set_geolocation(&mut self, position: Geolocation) -> Result<(), ScrapeError>;
}

/// Prepares a new page for its step before it navigates.
#[async_trait]
pub trait PageSetup<P: NewPage>: Send + Sync + 'static {
    /// Set `page` up for the step `ctx` describes, before it navigates.
    ///
    /// # Errors
    /// [`ScrapeError`] when the page cannot be set up at all, which fails the step.
    async fn set_up(&self, page: &mut P, ctx: &FetchContext) -> Result<(), ScrapeError>;
}

/// The standard heavy engine's own setup of a new page: nothing.
pub(crate) struct NoSetup;

#[async_trait]
impl<P: NewPage> PageSetup<P> for NoSetup {
    async fn set_up(&self, _: &mut P, _: &FetchContext) -> Result<(), ScrapeError> {
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/tool/setup.rs"]
mod tests;
