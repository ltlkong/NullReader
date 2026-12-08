//! Where the learned rows are kept, as an interface, and what its followers hear.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::{Level, Of};
use crate::stores::{BusError, Hear};

/// What a count wrote, as the store's followers hear it.
#[derive(Debug, Clone, PartialEq)]
pub struct Changed {
    /// The level written.
    pub of: Of,
    /// The field written: `<row> <day> <counter>`, or the vendor's.
    pub field: String,
    /// What was added to the field, or the vendor it was set to.
    pub value: String,
}

/// Where the learned rows are kept: read by level, and followed as counts write them.
#[async_trait]
pub trait LearningStore: Send + Sync + 'static {
    /// Each of `of`'s levels, in their order, at once.
    async fn read(&self, of: &[Of]) -> Result<Vec<Level>, BusError>;

    /// Tell `hear` every field a count wrote, in order, until `shutdown`.
    fn follow(&self, shutdown: CancellationToken, hear: Hear<Changed>);
}
