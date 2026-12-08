//! The task timetable (`nr:sched:task`, [`tasks::TIMETABLE`]), run by [`sched::run`]. An entry
//! records what happened and hands the task back to the planners; the worker decides nothing.

use nr_shared::sched;
use nr_shared::stores::Stores;
use nr_shared::tasks::{self, TaskDue, Tasks};
use tokio_util::sync::CancellationToken;

/// Run the tasks' timetable until `shutdown`.
pub(crate) fn spawn(stores: &Stores, tasks: Tasks, shutdown: CancellationToken) {
    tokio::spawn(sched::run(
        stores.timetable(tasks::TIMETABLE),
        stores.clock(),
        sched::Taking::Once,
        Vec::new(),
        shutdown,
        move |entry: TaskDue, now_ms| {
            let tasks = tasks.clone();
            async move { wake(&tasks, &entry, now_ms).await }
        },
    ));
}

/// Run `due`, fallen due at `now_ms`.
pub(crate) async fn wake(tasks: &Tasks, due: &TaskDue, now_ms: u64) -> Result<(), sched::Failed> {
    tasks
        .run_due(due, now_ms)
        .await
        .map_err(sched::Failed::from)
}

#[cfg(test)]
#[path = "../../../tests/unit/services/wake/mod.rs"]
mod tests;
