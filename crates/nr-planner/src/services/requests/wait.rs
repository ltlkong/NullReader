//! Waiting for a sync request's result.

use std::time::Duration;

use nr_shared::api::SYNC_GRACE_MS;

use super::waiters::Waiter;
use nr_shared::http::ApiError;
use nr_shared::records::state::{self, State};

use super::RequestService;

/// How long a sync request waits past its task's deadline.
pub(super) const SYNC_GRACE: Duration = Duration::from_millis(SYNC_GRACE_MS);

impl RequestService {
    /// Wait until the completion message arrives or the task's deadline plus [`SYNC_GRACE`] passes.
    pub(crate) async fn wait(
        &self,
        waiter: Waiter,
        deadline_at_ms: u64,
    ) -> Result<State, ApiError> {
        let id = waiter.id();
        let now = self.tasks.clock().now_ms();
        if let Some(result) = waiter.wait(budget(deadline_at_ms, now, SYNC_GRACE)).await {
            return Ok(State::Finished(Box::new(result)));
        }
        // The task exists: an error reading it says which, so the caller can poll it once the store
        // is back.
        state::of(&self.tasks, id, || self.records.find(id))
            .await
            .map_err(|err| ApiError::from(err).for_task(id))?
            .ok_or_else(|| ApiError::internal("the task's row is gone from Postgres").for_task(id))
    }
}

/// How long a sync request waits.
pub(super) fn budget(deadline_at_ms: u64, now_ms: u64, grace: Duration) -> Duration {
    Duration::from_millis(deadline_at_ms.saturating_sub(now_ms)) + grace
}

#[cfg(test)]
#[path = "../../../tests/unit/services/requests/wait.rs"]
mod tests;
