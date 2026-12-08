use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use tokio_util::sync::CancellationToken;

/// A step's exit traffic, counted by its engine as bytes cross, stopping once it reaches the step's
/// allowance.
#[derive(Debug, Clone, Default)]
pub struct Traffic(Arc<Count>);

#[derive(Debug, Default)]
struct Count {
    bytes: AtomicU64,
    /// What the step may send and receive; none: no limit.
    left: Option<u64>,
    spent: CancellationToken,
}

impl Traffic {
    /// The count of a step given `left` bytes.
    pub fn new(left: u64) -> Self {
        let count = Count {
            left: Some(left),
            ..Count::default()
        };
        if left == 0 {
            count.spent.cancel();
        }
        Self(Arc::new(count))
    }

    /// Count `bytes` more that crossed the exit, spending the step's traffic once the count reaches
    /// what it was given.
    pub fn cross(&self, bytes: u64) {
        let count = self
            .0
            .bytes
            .fetch_add(bytes, Ordering::Relaxed)
            .saturating_add(bytes);
        if self.0.left.is_some_and(|left| count >= left) {
            self.0.spent.cancel();
        }
    }

    /// The bytes counted so far.
    pub fn bytes(&self) -> u64 {
        self.0.bytes.load(Ordering::Relaxed)
    }

    /// What the step may still send and receive; none: no limit.
    pub fn left(&self) -> Option<u64> {
        self.0.left.map(|left| left.saturating_sub(self.bytes()))
    }

    /// Whether the count reached what the step was given (at once when it was given nothing).
    pub fn is_spent(&self) -> bool {
        self.0.spent.is_cancelled()
    }

    /// Resolves once the count reached what the step was given, with what that was.
    pub async fn spent(&self) -> u64 {
        match self.0.left {
            Some(left) => {
                self.0.spent.cancelled().await;
                left
            }
            None => std::future::pending().await,
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/context/traffic.rs"]
mod tests;
