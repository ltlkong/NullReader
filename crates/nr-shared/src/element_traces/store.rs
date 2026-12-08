//! Where each origin's element traces are kept, as an interface.

use async_trait::async_trait;

use super::{KeptElement, LearnedElement};
use crate::stores::BusError;

/// Where each origin's element traces are kept.
#[async_trait]
pub trait ElementTraceStore: Send + Sync {
    /// What `origin` keeps of each of `selectors` (their keys), at the first of `places` that keeps
    /// any of its fields, in their order, in one read.
    async fn read(
        &self,
        origin: &str,
        places: &[String],
        selectors: &[String],
    ) -> Result<Vec<KeptElement>, BusError>;

    /// Keep what one page taught of its selectors at `place` of `origin`, each field written
    /// forgotten at `forgotten_at_ms`, in one write.
    async fn keep(
        &self,
        origin: &str,
        place: &str,
        learned: &[LearnedElement],
        forgotten_at_ms: u64,
    ) -> Result<(), BusError>;
}
