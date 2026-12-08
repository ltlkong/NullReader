//! What the extensions use: the stream of the tasks that ended, and background steps, which are no
//! task (an earn or a probe).

use tokio_util::sync::CancellationToken;

use super::{StepItem, Tasks, item_id};
use crate::model::{ScrapeJob, ScraperKind, StepRecord, TaskEnded, TaskId};
use crate::pool;
use crate::stores::{BusError, Changes};

impl Tasks {
    /// Every task with an address that ended (once Postgres holds it), until `shutdown`.
    pub fn ended(&self, shutdown: CancellationToken) -> Changes<TaskEnded> {
        self.backend.ended(shutdown)
    }

    /// Set background step `job` in the pool of scraper kind `kind`, behind every user's step there
    /// ([`pool::behind`]) and without a tag.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn offer_background(
        &self,
        kind: &ScraperKind,
        job: &ScrapeJob,
        now_ms: u64,
    ) -> Result<bool, BusError> {
        let (pool, item) = (pool::steps(kind), item_id(job.task_id, 0));
        let item = StepItem {
            pool: &pool,
            id: &item,
        };
        self.backend
            .offer_background(item, job, pool::behind(now_ms), now_ms)
            .await
    }

    /// The record of background step `job_id`, once it reported.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, or the record kept does not decode.
    pub async fn background_result(&self, job_id: TaskId) -> Result<Option<StepRecord>, BusError> {
        self.backend.background_result(job_id).await
    }

    /// The ids of the background steps that reported, until `shutdown`.
    pub fn background_results(&self, shutdown: CancellationToken) -> Changes<TaskId> {
        self.backend.background_results(shutdown)
    }

    /// Take background step `job_id` out of the pool of scraper kind `kind` (lost with its
    /// scraper).
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn remove_background(
        &self,
        kind: &ScraperKind,
        job_id: TaskId,
    ) -> Result<(), BusError> {
        let (pool, item) = (pool::steps(kind), item_id(job_id, 0));
        let item = StepItem {
            pool: &pool,
            id: &item,
        };
        self.backend.remove_background(job_id, item).await
    }
}
