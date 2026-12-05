//! The sweep of unfinished tasks: the backstop for a crash.
//!
//! Planners end every task, so one still `todo` in Postgres three minutes
//! past its deadline was left by a crash (a lost event or write). The sweep
//! ends it with what Valkey still has ([`Tasks::abandon`]): with live data,
//! it is finished and stored as a planner would ([`records::finish`],
//! [`Tasks::stored`]); without, it is failed in Postgres alone
//! ([`records::finish_lost`]). Either way the caller is answered and the end
//! announced.
//!
//! It sleeps until the earliest `todo` deadline is three minutes past (at
//! most three minutes) instead of scanning ([`sched::repeat`]).

use std::time::Duration;

use nr_shared::model::{Failure, FailureReason, TaskEnd, TaskId};
use nr_shared::records::{Db, Error, Finish};
use nr_shared::retry::Backoff;
use nr_shared::sched;
use nr_shared::tasks::{self, Abandoned, TaskSnapshot, Tasks};
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;

use crate::records;

/// How long (ms) past its deadline a task may stay `todo`.
const UNFINISHED_AFTER_MS: u64 = 180_000;

// A task set to end that its planner did not store is offered to the planners again before the
// sweep takes it for unfinished.
const _: () = assert!(2 * tasks::STORE_WITHIN_MS < UNFINISHED_AFTER_MS);
const BATCH: i64 = 500;
/// The wait before trying again after a pass failed.
const AGAIN_AFTER: Backoff = Backoff::new(Duration::from_millis(500), Duration::from_secs(30));

pub(crate) fn spawn(db: Db, tasks: Tasks, clock: Clock, shutdown: CancellationToken) {
    tokio::spawn(async move {
        sched::repeat(
            clock,
            AGAIN_AFTER,
            shutdown,
            "the sweep of unfinished tasks",
            || pass(&db, &tasks, &clock),
        )
        .await;
    });
}

/// End every task due, and say when the next one is.
async fn pass(db: &Db, tasks: &Tasks, clock: &Clock) -> anyhow::Result<u64> {
    let after = UNFINISHED_AFTER_MS;
    loop {
        let now = clock.now_ms();
        // A task made after this look falls due no sooner than this.
        let soonest = now + after;
        let due = match records::earliest_deadline(db).await? {
            Some(deadline) => deadline + after,
            None => return Ok(soonest),
        };
        if due > now {
            return Ok(due.min(soonest));
        }
        let due = records::unfinished(db, now - after, BATCH).await?;
        for id in &due {
            end(db, tasks, *id, now).await?;
        }
        if !due.is_empty() {
            tracing::info!(ended = due.len(), "unfinished tasks ended by the sweep");
        }
        // Then look again: for more due, or for when the next one is.
    }
}

/// End task `id`, still `todo` three minutes after its deadline, at
/// `now_ms`. A task whose write Postgres refused is failed in Postgres
/// alone, with that refusal: written again, it would be refused again at
/// every pass.
async fn end(db: &Db, tasks: &Tasks, id: TaskId, now_ms: u64) -> anyhow::Result<()> {
    let snapshot = match tasks.abandon(id, now_ms).await? {
        Abandoned::Gone => {
            return lost_end(db, tasks, id, None, (&gone(), &TaskEnd::Deadline), now_ms).await;
        }
        Abandoned::Ending(snapshot) => *snapshot,
    };
    let refused = match &snapshot.result {
        Some(result) => match records::finish(db, &snapshot, result, now_ms).await {
            Ok(finish) => {
                let held = finish.answer(result);
                tasks.stored(&snapshot.spec, Some(&snapshot), &held).await?;
                return Ok(());
            }
            Err(Error::Refused(err)) => err.to_string(),
            Err(err) => return Err(err.into()),
        },
        None => "its live data has no result after it was set to end".to_string(),
    };
    let failure = Failure::new(
        FailureReason::Storage,
        format!("the finished task could not be written to Postgres: {refused}"),
    );
    lost_end(
        db,
        tasks,
        id,
        Some(&snapshot),
        (&failure, &TaskEnd::Unrecorded),
        now_ms,
    )
    .await
}

/// The failure of a task whose live data is gone: what it waited on went with it, so none is named.
fn gone() -> Failure {
    Failure::new(
        FailureReason::Timeout,
        "not finished three minutes after its deadline, and its live data is gone",
    )
}

/// Fail task `id` in Postgres alone at `now_ms` with `failure`, ended so for why its [`TaskEnd`]
/// says.
async fn lost_end(
    db: &Db,
    tasks: &Tasks,
    id: TaskId,
    snapshot: Option<&TaskSnapshot>,
    (failure, ended): (&Failure, &TaskEnd),
    now_ms: u64,
) -> anyhow::Result<()> {
    let (finish, spec) = records::finish_lost(db, id, failure, ended, now_ms).await?;
    match (finish, spec, snapshot) {
        (Finish::Stored(held), Some(spec), _) => tasks.stored(&spec, None, &held).await?,
        (Finish::NoRow, _, Some(snapshot)) => {
            let ended = snapshot.result.clone().unwrap_or_else(|| {
                tasks::decide::failed(&snapshot.spec, failure.clone(), ended.clone(), now_ms)
            });
            let held = Finish::NoRow.answer(&ended);
            tasks.stored(&snapshot.spec, Some(snapshot), &held).await?;
        }
        (Finish::NoRow, _, None) => {
            tracing::error!(task_id = %id, "Postgres has no row for the task and its live data is gone: no one is answered");
        }
        // Finished meanwhile, by the write that answered it.
        (Finish::Stored(_) | Finish::Before(_), _, _) => {}
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/services/sweep.rs"]
mod tests;
