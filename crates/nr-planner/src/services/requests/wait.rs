//! Waiting for a sync request's result.

use nr_shared::api::SYNC_GRACE_MS;

use super::waiters::Waiter;
use nr_shared::http::ApiError;
use nr_shared::records::state::{self, State};

use super::RequestService;

impl RequestService {
    /// Wait until the completion message arrives or the task's deadline plus [`SYNC_GRACE_MS`]
    /// passes, on the one clock.
    pub(crate) async fn wait(
        &self,
        waiter: Waiter,
        deadline_at_ms: u64,
    ) -> Result<State, ApiError> {
        let id = waiter.id();
        let until_ms = deadline_at_ms.saturating_add(SYNC_GRACE_MS);
        if let Some(result) = waiter.wait(&self.tasks.clock(), until_ms).await {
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

#[cfg(test)]
#[path = "../../../tests/unit/services/requests/wait.rs"]
mod tests;
