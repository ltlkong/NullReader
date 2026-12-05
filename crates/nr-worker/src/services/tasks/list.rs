//! The tasks a page at a time, newest first, by what their rows hold
//! (`GET /v1/tasks`): the cursor a page gives is the id of its last task,
//! so tasks made while a caller pages move no page it reads. Each task's
//! status is told by the one rule ([`state::status`]): a row held
//! as `todo` is asked of the task store, all of a page's in one read.

use nr_shared::api::{FailureView, Page, TaskSummary};
use nr_shared::model::{LiveState, TaskId};
use nr_shared::records::{Listed, state};

use super::TaskService;
use crate::records;
use nr_shared::http::ApiError;

impl TaskService {
    /// The page of at most `size` tasks made before `after`, newest first.
    pub(crate) async fn list(
        &self,
        after: Option<TaskId>,
        size: u32,
    ) -> Result<Page<TaskSummary>, ApiError> {
        // One more than the page holds tells whether a page follows.
        let rows = records::newest(&self.db, after, i64::from(size) + 1).await?;
        let open: Vec<TaskId> = rows
            .iter()
            .take(size as usize)
            .filter(|row| row.status.is_none())
            .map(|row| row.spec.id)
            .collect();
        let mut live = self.tasks.statuses(&open).await?.into_iter();
        let live = rows
            .iter()
            .map(|row| {
                if row.status.is_none() {
                    live.next().flatten()
                } else {
                    None
                }
            })
            .collect();
        Ok(page_of(rows, live, size))
    }
}

/// The page of `rows`, read one past `size`, with where each open one stands in the task store
/// (`live`, in their order).
fn page_of(mut rows: Vec<Listed>, live: Vec<Option<LiveState>>, size: u32) -> Page<TaskSummary> {
    let size = size as usize;
    let more = rows.len() > size;
    rows.truncate(size);
    let next = rows
        .last()
        .filter(|_| more)
        .map(|last| last.spec.id.to_string());
    Page {
        items: rows.into_iter().zip(live).map(summary).collect(),
        next,
    }
}

/// A listed task as the caller sees it, `live` where it stands in the task store.
fn summary((task, live): (Listed, Option<LiveState>)) -> TaskSummary {
    let finished = task.status.is_some();
    TaskSummary {
        task_id: task.spec.id,
        task_type: task.spec.type_spec.task_type(),
        url: task.spec.original_url,
        parent_id: task.spec.parent,
        status: state::status(task.status, live),
        created_at_ms: task.spec.created_at_ms,
        finished_at_ms: task.finished_at_ms,
        total_ms: task.total_ms.filter(|_| finished),
        error: task.error.map(FailureView::from),
        ended: task.ended,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/tasks/list.rs"]
mod tests;
