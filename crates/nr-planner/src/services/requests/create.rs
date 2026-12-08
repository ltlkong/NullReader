//! The one way a task is made, whatever it is: its spec built ([`spec::build`]), then one Postgres
//! insert and one Valkey write. The country is chosen as its spec is built and the deadline set by
//! type (`planner.deadline_ms`).
//!
//! Ordering, and why:
//! 1. Register the waiter first: the task may finish as soon as it is
//!    pooled, and pub/sub does not buffer.
//! 2. Write the Postgres row before Valkey: the end is an `UPDATE` of the
//!    `todo` row, which must exist.
//! 3. An uploaded file is stored next, before its task is live.
//! 4. One atomic Valkey write: live hash, pool item (a parse's parses) and
//!    deadline. A task is never live without its deadline.
//!
//! If the file is not stored or the Valkey write fails, the caller gets an error and the `todo`
//! row is ended by the worker's sweep.

use bytes::Bytes;
use nr_shared::http::ApiError;
use nr_shared::model::{TaskId, TaskSpec, UploadSpec};
use nr_shared::producer::Conversion;

use super::waiters::Waiter;
use super::{RequestService, spec};
use crate::helpers::validation::ValidRequest;

pub(crate) struct Created {
    pub id: TaskId,
    pub deadline_at_ms: u64,
    /// Present for sync requests.
    pub waiter: Option<Waiter>,
}

/// How a task whose row is written is made live.
pub(super) enum Live {
    /// A task to plan: its pool item and deadline (`Tasks::create`).
    Planned,
    /// An uploaded file's parse: the file stored, then running with its parses set
    /// (`Tasks::create_parsing`).
    Upload {
        file: UploadSpec,
        bytes: Bytes,
        conversions: Vec<Conversion>,
    },
}

impl RequestService {
    /// Make the task `req` asks.
    ///
    /// # Errors
    /// [`ApiError`]: a store not reached.
    pub(crate) async fn create(&self, req: ValidRequest) -> Result<Created, ApiError> {
        let clock = self.tasks.clock();
        let (id, now) = (clock.new_id(), clock.now_ms());
        // Held, so no round trip: the countries the exits serve now.
        let origin = req.url.origin.clone();
        let serves = self.countries.served(&origin).await?;
        let spec = spec::build(
            id,
            req,
            now,
            &self.limits,
            &self.instance,
            serves,
            self.countries.default,
        );
        self.make(spec, Live::Planned, now).await
    }

    /// Make `spec`'s task at `now`, made live by `live`.
    pub(super) async fn make(
        &self,
        spec: TaskSpec,
        live: Live,
        now: u64,
    ) -> Result<Created, ApiError> {
        // Dropped (and thereby unregistered) on any early return below.
        let waiter = spec.reply_to.is_some().then(|| self.register(spec.id));
        self.records.insert(&spec).await?;
        match live {
            Live::Planned => self.tasks.create(&spec, now).await?,
            Live::Upload {
                file,
                bytes,
                conversions,
            } => {
                self.files
                    .write(&file.storage_key, &file.content_type, bytes)
                    .await
                    .map_err(|err| ApiError::dependency("storage", &err))?;
                self.tasks
                    .create_parsing(&spec, &file, &conversions, now)
                    .await?;
            }
        }
        tracing::debug!(
            task_id = %spec.id,
            task_type = spec.type_spec.task_type().as_str(),
            "task created"
        );
        Ok(Created {
            id: spec.id,
            deadline_at_ms: spec.deadline_at_ms,
            waiter,
        })
    }
}
