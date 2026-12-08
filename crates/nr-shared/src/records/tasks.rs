//! The SQL of the `tasks` table.

use futures::{Stream, StreamExt};
use sqlx::types::Json;

use super::{Db, Error};
use crate::model::{
    Artifact, BatchPage, CrawlPage, Ended, Failure, FailureReason, GivenUpStep, NotMade,
    ParseRecord, Plan, ScraperKind, ServedFrom, StepId, StepRecord, TaskEnd, TaskId, TaskResult,
    TaskSpec, TaskStatus,
};
use crate::tasks::TaskSnapshot;
use crate::tasks::cache::{self, Holds, StoredPage};

/// A task as its row holds it.
#[derive(Debug, Clone)]
pub enum Stored {
    /// Created, not finished yet (Postgres has no intermediate states).
    Todo,
    /// Finished, with what the finish write stored.
    Finished(Box<TaskResult>),
}

/// A `timestamptz` column read as unix ms.
macro_rules! ms_of {
    ($column:literal) => {
        concat!("(extract(epoch FROM ", $column, ") * 1000)::bigint")
    };
}

/// The columns a task's state is read from.
#[derive(Debug, sqlx::FromRow)]
struct EndRow {
    status: String,
    artifacts: Json<Vec<Artifact>>,
    error: Option<Json<Failure>>,
    ended: Option<Json<TaskEnd>>,
    kind: Option<String>,
    total_ms: Option<i64>,
    pages: Option<Json<Vec<CrawlPage>>>,
    not_made: Option<Json<Vec<NotMade>>>,
    results: Option<Json<Vec<BatchPage>>>,
    served_from: Option<TaskId>,
    page_step: Option<i16>,
    fetched_at_ms: Option<i64>,
}

/// The columns of an [`EndRow`], as a query selects them.
macro_rules! end_columns {
    () => {
        concat!(
            "status::text AS status, artifacts, error, ended, kind, total_ms, pages, not_made, \
             results, served_from, page_step, ",
            ms_of!("fetched_at"),
            " AS fetched_at_ms"
        )
    };
}

/// The columns an [`EndRow`] is selected of, as a statement returns them.
macro_rules! end_returned {
    () => {
        "status, artifacts, error, ended, kind, total_ms, pages, not_made, results, served_from, \
         page_step, fetched_at"
    };
}

/// A unix time in ms as SQL reads a bound `bigint` parameter (`$n`).
macro_rules! at_ms {
    ($n:literal) => {
        concat!(
            "('epoch'::timestamptz + $",
            $n,
            "::bigint * interval '1 millisecond')"
        )
    };
}

/// A unix time in ms as a bound `bigint`: every time a service reads is well inside both ranges.
fn bound_ms(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}

/// A `bigint` read back as unix ms (a time or a duration: never negative as written).
fn read_ms(ms: i64) -> u64 {
    ms.max(0) as u64
}

/// A `smallint` read back as a step's id.
fn step_of(step: i16) -> Result<StepId, Error> {
    StepId::try_from(step).map_err(|_| undecodable(format!("no step's id in postgres: {step}")))
}

/// A row that does not read as the code reads it.
fn undecodable(what: String) -> Error {
    Error::Failed(sqlx::Error::Decode(what.into()))
}

/// The one reading of a row's status: none for `todo`, else how it
/// ended. The `task_status` enum is `todo | success | failed`; anything
/// else is [`undecodable`].
fn status_of(status: &str) -> Result<Option<Ended>, Error> {
    if status == TaskStatus::Todo.as_str() {
        return Ok(None);
    }
    status
        .parse::<Ended>()
        .map(Some)
        .map_err(|_| undecodable(format!("unexpected task status in postgres: {status}")))
}

/// The one mapping of a row to a task's state.
fn result_of(id: TaskId, row: EndRow) -> Result<Stored, Error> {
    let Some(status) = status_of(&row.status)? else {
        return Ok(Stored::Todo);
    };
    let total_ms = row.total_ms.map_or(0, read_ms);
    let results = row.results.map_or_default(|r| r.0);
    let served_from = match (row.served_from, row.page_step, row.fetched_at_ms) {
        (None, ..) => None,
        (Some(task_id), Some(step), Some(fetched_at_ms)) => Some(ServedFrom {
            task_id,
            step_id: step_of(step)?,
            fetched_at_ms: read_ms(fetched_at_ms),
        }),
        (Some(from), ..) => {
            return Err(undecodable(format!(
                "task {id} names task {from} it was served from without the step and its time"
            )));
        }
    };
    let result = match status {
        Ended::Success => TaskResult::Success {
            task_id: id,
            total_ms,
            artifacts: row.artifacts.0,
            scraper: row
                .kind
                .map(|kind| {
                    ScraperKind::parse(kind.clone()).map_err(|why| {
                        undecodable(format!("unknown scraper kind in postgres: {kind}: {why}"))
                    })
                })
                .transpose()?,
            pages: row.pages.map_or_default(|p| p.0),
            not_made: row.not_made.map_or_default(|n| n.0),
            results,
            served_from,
        },
        Ended::Failed => {
            let (Some(cause), Some(ended)) = (row.error, row.ended) else {
                return Err(undecodable(format!(
                    "task {id} is failed in postgres without its failure and why it ended"
                )));
            };
            TaskResult::Failed {
                task_id: id,
                total_ms,
                cause: cause.0,
                ended: ended.0,
                results,
            }
        }
    };
    Ok(Stored::Finished(Box::new(result)))
}

/// Insert a new task as `todo`: [`insert_all`] of it alone.
///
/// # Errors
///
/// As [`insert_all`].
pub async fn insert(db: &Db, spec: &TaskSpec) -> Result<(), Error> {
    insert_all(db, std::slice::from_ref(spec)).await
}

/// Insert new tasks as `todo`, in one statement (a crawl's or a map's
/// children its turn makes): each spec stored whole in `request`, so the
/// durable record holds exactly what the pipeline was asked to do, with
/// its type ([`crate::model::TaskTypeSpec::task_type`]), its parent, its
/// deadline and when it was made ([`TaskSpec::created_at_ms`], the
/// planner's clock) beside it.
///
/// # Errors
///
/// [`Error`] when Postgres cannot be reached or the query fails, a
/// row with a task's id exists, or a child's parent has no row; then none
/// is inserted.
pub async fn insert_all(db: &Db, specs: &[TaskSpec]) -> Result<(), Error> {
    let ids: Vec<TaskId> = specs.iter().map(|s| s.id).collect();
    let requests: Vec<Json<&TaskSpec>> = specs.iter().map(Json).collect();
    let types: Vec<&str> = specs
        .iter()
        .map(|s| s.type_spec.task_type().as_str())
        .collect();
    let parents: Vec<Option<TaskId>> = specs.iter().map(|s| s.parent).collect();
    let deadlines: Vec<i64> = specs.iter().map(|s| bound_ms(s.deadline_at_ms)).collect();
    let created: Vec<i64> = specs.iter().map(|s| bound_ms(s.created_at_ms)).collect();
    sqlx::query(
        "INSERT INTO tasks (id, status, request, task_type, parent_id, deadline_at, created_at)
         SELECT id, 'todo'::task_status, request, task_type::task_type, parent_id,
                'epoch'::timestamptz + deadline_at_ms * interval '1 millisecond',
                'epoch'::timestamptz + created_at_ms * interval '1 millisecond'
           FROM UNNEST($1::uuid[], $2::jsonb[], $3::text[], $4::uuid[], $5::bigint[], $6::bigint[])
             AS t (id, request, task_type, parent_id, deadline_at_ms, created_at_ms)",
    )
    .bind(ids)
    .bind(requests)
    .bind(types)
    .bind(parents)
    .bind(deadlines)
    .bind(created)
    .execute(db)
    .await?;
    Ok(())
}

/// Task `id`'s state, `None` when it has no row.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn find(db: &Db, id: TaskId) -> Result<Option<Stored>, Error> {
    let row: Option<EndRow> = sqlx::query_as(concat!(
        "SELECT ",
        end_columns!(),
        " FROM tasks WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?;
    row.map(|row| result_of(id, row)).transpose()
}

/// The results of those of `ids` that are finished, in one query.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn finished(db: &Db, ids: &[TaskId]) -> Result<Vec<TaskResult>, Error> {
    #[derive(sqlx::FromRow)]
    struct IdRow {
        id: TaskId,
        #[sqlx(flatten)]
        end: EndRow,
    }
    let rows: Vec<IdRow> = sqlx::query_as(concat!(
        "SELECT id, ",
        end_columns!(),
        " FROM tasks WHERE id = ANY($1) AND status <> 'todo'"
    ))
    .bind(ids)
    .fetch_all(db)
    .await?;
    let mut results = Vec::with_capacity(rows.len());
    for row in rows {
        if let Stored::Finished(result) = result_of(row.id, row.end)? {
            results.push(*result);
        }
    }
    Ok(results)
}

/// A task as a list of tasks reads it.
#[derive(Debug, Clone)]
pub struct Listed {
    /// The request as accepted (written at creation).
    pub spec: TaskSpec,
    /// How it ended, as the row holds it; none while it is `todo`.
    pub status: Option<Ended>,
    /// Why it failed, once it failed.
    pub error: Option<Failure>,
    /// Why it ended so, once it failed.
    pub ended: Option<TaskEnd>,
    /// From its creation until it finished, once it finished.
    pub total_ms: Option<u64>,
    /// When the finish write happened (unix ms, from the `timestamptz`).
    pub finished_at_ms: Option<u64>,
}

/// The columns a listed task is read from.
#[derive(Debug, sqlx::FromRow)]
struct ListedRow {
    request: Json<TaskSpec>,
    status: String,
    error: Option<Json<Failure>>,
    ended: Option<Json<TaskEnd>>,
    total_ms: Option<i64>,
    finished_at_ms: Option<i64>,
}

/// Tasks newest first, those made before `$1` (an id, or none) at most `$2`, by the primary key's
/// index whether `$1` is given or not.
pub(crate) const NEWEST: &str = concat!(
    "SELECT request, status::text AS status, error, ended, total_ms, ",
    ms_of!("finished_at"),
    " AS finished_at_ms FROM tasks
      WHERE id < coalesce($1::uuid, 'ffffffff-ffff-ffff-ffff-ffffffffffff'::uuid)
      ORDER BY id DESC LIMIT $2"
);

/// Tasks newest first, those made before `before` (an id a list gave) when it is given, at most
/// `limit`.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails, or a column does not decode.
pub async fn newest(db: &Db, before: Option<TaskId>, limit: i64) -> Result<Vec<Listed>, Error> {
    // Newest first by the primary key's index: ids are UUID v7, which sort by when they were made.
    let rows: Vec<ListedRow> = sqlx::query_as(NEWEST)
        .bind(before)
        .bind(limit)
        .fetch_all(db)
        .await?;
    rows.into_iter()
        .map(|row| {
            Ok(Listed {
                spec: row.request.0,
                status: status_of(&row.status)?,
                error: row.error.map(|e| e.0),
                ended: row.ended.map(|e| e.0),
                total_ms: row.total_ms.map(read_ms),
                finished_at_ms: row.finished_at_ms.map(read_ms),
            })
        })
        .collect()
}

/// Everything the durable record holds of a task, for its detail.
#[derive(Debug, Clone)]
pub struct StoredTask {
    /// The request as accepted (written at creation).
    pub spec: TaskSpec,
    /// `Todo` until the finish write, which brings the rest.
    pub state: Stored,
    /// The plan without proxy URLs, with when each step was set in its pool.
    pub plan: Option<Plan>,
    /// Every step's record (empty until the finish write).
    pub attempts: Vec<StepRecord>,
    /// Every step given up without a record (empty until the finish write).
    pub given_up: Vec<GivenUpStep>,
    /// The record of every parse the winning step set that recorded, by step and parser type.
    pub parses: Vec<ParseRecord>,
    /// When the finish write happened (unix ms, from the `timestamptz`).
    pub finished_at_ms: Option<u64>,
}

/// The whole row of a task: what was written at its creation and at its end.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails, or a column does not decode.
pub async fn find_detail(db: &Db, id: TaskId) -> Result<Option<StoredTask>, Error> {
    #[derive(sqlx::FromRow)]
    struct DetailRow {
        request: Json<TaskSpec>,
        plan: Option<Json<Plan>>,
        attempts: Option<Json<Vec<StepRecord>>>,
        given_up: Option<Json<Vec<GivenUpStep>>>,
        parses: Option<Json<Vec<ParseRecord>>>,
        finished_at_ms: Option<i64>,
        #[sqlx(flatten)]
        end: EndRow,
    }
    let row: Option<DetailRow> = sqlx::query_as(concat!(
        "SELECT request, plan, attempts, given_up, parses, ",
        ms_of!("finished_at"),
        " AS finished_at_ms, ",
        end_columns!(),
        " FROM tasks WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    Ok(Some(StoredTask {
        spec: row.request.0,
        state: result_of(id, row.end)?,
        plan: row.plan.map(|p| p.0),
        attempts: row.attempts.map_or_default(|a| a.0),
        given_up: row.given_up.map_or_default(|g| g.0),
        parses: row.parses.map_or_default(|p| p.0),
        finished_at_ms: row.finished_at_ms.map(read_ms),
    }))
}

/// What a finishing write found.
#[derive(Debug, Clone)]
pub enum Finish {
    /// This write finished the task.
    Stored(TaskResult),
    /// The task was finished before (a replay, or the sweep): what it holds.
    Before(TaskResult),
    /// No row for the task: a task's row is written before anything of it is in Valkey, and only a
    /// finished one is removed.
    NoRow,
}

impl Finish {
    /// What the caller of the task `ended` is answered with.
    pub fn answer(self, ended: &TaskResult) -> TaskResult {
        match self {
            Finish::Stored(held) | Finish::Before(held) => held,
            Finish::NoRow => {
                tracing::error!(task_id = %ended.task_id(), "Postgres has no row for the task: it is answered with that failure");
                no_row(ended.task_id(), ended.total_ms())
            }
        }
    }
}

/// The failure a task with no row is answered with: an invariant broken, ours.
fn no_row(id: TaskId, total_ms: u64) -> TaskResult {
    TaskResult::Failed {
        task_id: id,
        total_ms,
        cause: Failure::new(
            FailureReason::Storage,
            "the task has no row in Postgres to write its end to",
        ),
        ended: TaskEnd::Unrecorded,
        results: Vec::new(),
    }
}

/// What a finishing statement answers: whether this statement wrote the row, and the row as it is.
#[derive(Debug, sqlx::FromRow)]
struct FinishRow {
    written: bool,
    #[sqlx(flatten)]
    end: EndRow,
}

/// Write a finished task at `at_ms` (writer's clock): its `result` plus
/// everything it accumulated in Valkey (plan, step records, given-up steps,
/// parse records). The only write after creation; an already finished task
/// is not rewritten (`WHERE status = 'todo'` plus the state-machine
/// trigger), and the answer is what Postgres holds either way.
///
/// # Errors
///
/// [`Error`] when Postgres cannot be reached or the query fails;
/// [`Error::Failed`] when the row's status or winning kind is unknown, or it
/// is still `todo` after the write.
pub async fn finish(
    db: &Db,
    snapshot: &TaskSnapshot,
    result: &TaskResult,
    at_ms: u64,
) -> Result<Finish, Error> {
    // Scrapers needed the proxy URLs while the task ran.
    let stored_plan = snapshot.plan.as_ref().map(Plan::without_proxy_urls);
    let parses: Vec<&ParseRecord> = snapshot
        .parses
        .iter()
        .filter_map(|p| p.record.as_ref())
        .collect();
    // The row's columns after the `UPDATE` when it changed the row, else as
    // they are now. One statement: the write and the read of what is held
    // cannot disagree. The read when the `UPDATE` changed nothing locks the
    // row (`FOR SHARE`), so it reads the latest committed version: a finish
    // that committed while this statement waited for the row is read as
    // it was stored, not as the `todo` row of this statement's snapshot.
    let (pages, not_made, results): (&[CrawlPage], &[NotMade], &[BatchPage]) = match result {
        TaskResult::Success {
            pages,
            not_made,
            results,
            ..
        } => (pages, not_made, results),
        TaskResult::Failed { results, .. } => (&[], &[], results),
    };
    let failure = result.failure();
    // The page it delivered: one its own step fetched, which later scrapes may be served from, or
    // the stored page it was served from.
    let fetched = cache::fetched(snapshot, result);
    let served = match result {
        TaskResult::Success { served_from, .. } => *served_from,
        TaskResult::Failed { .. } => None,
    };
    let page: Option<(StepId, u64)> = match (&fetched, served) {
        (Some(fetched), _) => Some((fetched.step, fetched.fetched_at_ms)),
        (None, Some(served)) => Some((served.step_id, served.fetched_at_ms)),
        (None, None) => None,
    };
    let row: Option<FinishRow> = sqlx::query_as(concat!(
        "WITH upd AS (
                UPDATE tasks
                   SET status = $2::task_status, plan = $3, attempts = $4, artifacts = $5,
                       error = $6, kind = $7, total_ms = $8, given_up = $9, parses = $10,
                       pages = $11, not_made = $12, ended = $13, results = $15,
                       cache_key = $16, cache_holds = $17, page_step = $18, fetched_at = ",
        at_ms!(19),
        ", served_from = $20, finished_at = ",
        at_ms!(14),
        "
                 WHERE id = $1 AND status = 'todo'
             RETURNING ",
        end_returned!(),
        "),
             held AS (
                SELECT ",
        end_returned!(),
        "
                  FROM tasks
                 WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM upd)
                   FOR SHARE)
             SELECT true AS written, ",
        end_columns!(),
        " FROM upd
             UNION ALL
             SELECT false AS written, ",
        end_columns!(),
        " FROM held"
    ))
    .bind(result.task_id())
    .bind(result.status().as_str())
    .bind(stored_plan.as_ref().map(Json))
    .bind(Json(&snapshot.attempts))
    .bind(Json(result.artifacts()))
    .bind(failure.map(|(cause, _)| Json(cause)))
    .bind(result.scraper().map(ScraperKind::as_str))
    .bind(bound_ms(result.total_ms()))
    .bind(Json(&snapshot.given_up))
    .bind(Json(&parses))
    .bind((!pages.is_empty()).then_some(Json(pages)))
    .bind((!not_made.is_empty()).then_some(Json(not_made)))
    .bind(failure.map(|(_, ended)| Json(ended)))
    .bind(bound_ms(at_ms))
    .bind((!results.is_empty()).then_some(Json(results)))
    .bind(fetched.as_ref().map(|f| f.key.as_str()))
    .bind(fetched.as_ref().map(|f| f.holds.names()))
    .bind(page.map(|(step, _)| i16::try_from(step).unwrap_or(i16::MAX)))
    .bind(page.map(|(_, at)| bound_ms(at)))
    .bind(served.map(|s| s.task_id))
    .fetch_optional(db)
    .await?;
    finish_of(result.task_id(), row)
}

/// Fail a task whose live data is gone with `failure` (why: `ended`) at
/// `at_ms` (writer's clock). Returns what Postgres holds, with the request
/// when this write finished it.
///
/// # Errors
///
/// [`Error`] when Postgres cannot be reached or the query fails;
/// [`Error::Failed`] when the row's status or winning kind is unknown, or it
/// is still `todo` after the write.
pub async fn finish_lost(
    db: &Db,
    id: TaskId,
    failure: &Failure,
    ended: &TaskEnd,
    at_ms: u64,
) -> Result<(Finish, Option<TaskSpec>), Error> {
    #[derive(sqlx::FromRow)]
    struct LostRow {
        #[sqlx(flatten)]
        finish: FinishRow,
        request: Option<Json<TaskSpec>>,
    }
    // As in `finish`: one statement, the read of what is held locking the row.
    let row: Option<LostRow> = sqlx::query_as(concat!(
        "WITH upd AS (
            UPDATE tasks
               SET status = 'failed', error = $2, ended = $3, finished_at = ",
        at_ms!(4),
        ",
                   total_ms = (extract(epoch FROM ",
        at_ms!(4),
        " - created_at) * 1000)::bigint
             WHERE id = $1 AND status = 'todo'
         RETURNING ",
        end_returned!(),
        ", request),
         held AS (
            SELECT ",
        end_returned!(),
        "
              FROM tasks
             WHERE id = $1 AND NOT EXISTS (SELECT 1 FROM upd)
               FOR SHARE)
         SELECT true AS written, ",
        end_columns!(),
        ", request FROM upd
         UNION ALL
         SELECT false AS written, ",
        end_columns!(),
        ", NULL::jsonb AS request FROM held"
    ))
    .bind(id)
    .bind(Json(failure))
    .bind(Json(ended))
    .bind(bound_ms(at_ms))
    .fetch_optional(db)
    .await?;
    let Some(row) = row else {
        return Ok((Finish::NoRow, None));
    };
    let spec = row.request.map(|s| s.0);
    Ok((finish_of(id, Some(row.finish))?, spec))
}

/// What a finishing statement answered: whether it wrote the row, and the row as it is.
fn finish_of(id: TaskId, row: Option<FinishRow>) -> Result<Finish, Error> {
    let Some(row) = row else {
        return Ok(Finish::NoRow);
    };
    match result_of(id, row.end)? {
        Stored::Finished(held) if row.written => Ok(Finish::Stored(*held)),
        Stored::Finished(held) => Ok(Finish::Before(*held)),
        Stored::Todo => Err(undecodable(format!(
            "task {id} is todo after its finishing write"
        ))),
    }
}

/// The earliest deadline of a task still `todo`, in unix ms (read by the
/// index `tasks_open_idx`).
///
/// # Errors
///
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn earliest_deadline(db: &Db) -> Result<Option<u64>, Error> {
    let at: Option<i64> = sqlx::query_scalar(concat!(
        "SELECT ",
        ms_of!("min(deadline_at)"),
        " FROM tasks WHERE status = 'todo'"
    ))
    .fetch_one(db)
    .await?;
    Ok(at.map(read_ms))
}

/// Tasks still `todo` whose deadline is at `before_ms` (unix ms) or before
/// it, the earliest first, at most `limit`.
///
/// # Errors
///
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn unfinished(db: &Db, before_ms: u64, limit: i64) -> Result<Vec<TaskId>, Error> {
    Ok(sqlx::query_scalar(concat!(
        "SELECT id FROM tasks WHERE status = 'todo' AND deadline_at <= ",
        at_ms!(1),
        " ORDER BY deadline_at LIMIT $2"
    ))
    .bind(bound_ms(before_ms))
    .bind(limit)
    .fetch_all(db)
    .await?)
}

/// When the task finished longest ago did, in unix ms, of those that are no child.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn oldest_finished(db: &Db) -> Result<Option<u64>, Error> {
    let at: Option<i64> = sqlx::query_scalar(concat!(
        "SELECT ",
        ms_of!("min(finished_at)"),
        " FROM tasks WHERE status <> 'todo' AND parent_id IS NULL"
    ))
    .fetch_one(db)
    .await?;
    Ok(at.map(read_ms))
}

/// Tasks finished before `$1` (unix ms) that are no child, oldest first, at most `$2`.
pub(crate) const EXPIRED: &str = concat!(
    "SELECT id FROM tasks
  WHERE status <> 'todo' AND parent_id IS NULL AND finished_at < ",
    at_ms!(1),
    "
  ORDER BY finished_at LIMIT $2"
);

/// Tasks finished before `before_ms` (unix ms) that are no child, oldest first, at most `limit`.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn expired(db: &Db, before_ms: u64, limit: i64) -> Result<Vec<TaskId>, Error> {
    Ok(sqlx::query_scalar(EXPIRED)
        .bind(bound_ms(before_ms))
        .bind(limit)
        .fetch_all(db)
        .await?)
}

/// The children of `parents` (read by the index `tasks_parent_idx`), finished or not.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn children(db: &Db, parents: &[TaskId]) -> Result<Vec<TaskId>, Error> {
    Ok(
        sqlx::query_scalar("SELECT id FROM tasks WHERE parent_id = ANY($1)")
            .bind(parents)
            .fetch_all(db)
            .await?,
    )
}

/// Remove finished tasks' rows, each with its children's; returns how many of `ids` were removed.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn delete(db: &Db, ids: &[TaskId]) -> Result<u64, Error> {
    let done = sqlx::query("DELETE FROM tasks WHERE id = ANY($1) AND status <> 'todo'")
        .bind(ids)
        .execute(db)
        .await?;
    Ok(done.rows_affected())
}

/// Of `ids`, the tasks whose rows are kept.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn kept(db: &Db, ids: &[TaskId]) -> Result<Vec<TaskId>, Error> {
    Ok(
        sqlx::query_scalar("SELECT id FROM tasks WHERE id = ANY($1)")
            .bind(ids)
            .fetch_all(db)
            .await?,
    )
}

/// A stored page a lookup reads: the row of the task whose step fetched it.
#[derive(Debug, sqlx::FromRow)]
struct PageRow {
    id: TaskId,
    page_step: Option<i16>,
    fetched_at_ms: Option<i64>,
    cache_holds: Option<Vec<String>>,
    record: Option<Json<StepRecord>>,
}

/// The pages stored under key `key` ([`cache::cache_key`]) fetched at `since_ms` (unix ms) or after,
/// newest first, as they are read (by the index `tasks_cache_idx`): the reader takes the first that
/// serves it and reads no more.
pub fn stored_pages<'a>(
    db: &'a Db,
    key: &'a str,
    since_ms: u64,
) -> impl Stream<Item = Result<StoredPage, Error>> + Send + 'a {
    sqlx::query_as::<_, PageRow>(concat!(
        "SELECT id, page_step, ",
        ms_of!("fetched_at"),
        " AS fetched_at_ms, cache_holds,
                (SELECT a FROM jsonb_array_elements(attempts) a
                  WHERE (a->>'step_id')::int = page_step LIMIT 1) AS record
           FROM tasks
          WHERE cache_key = $1 AND fetched_at >= ",
        at_ms!(2),
        "
          ORDER BY fetched_at DESC"
    ))
    .bind(key)
    .bind(bound_ms(since_ms))
    .fetch(db)
    .map(|row| page_of(row?))
}

/// The one reading of a stored page's row.
fn page_of(row: PageRow) -> Result<StoredPage, Error> {
    let id = row.id;
    let (Some(step), Some(fetched_at_ms), Some(holds), Some(record)) = (
        row.page_step,
        row.fetched_at_ms,
        row.cache_holds,
        row.record,
    ) else {
        return Err(undecodable(format!(
            "task {id} holds a cache key without its step, its time, what it holds or its record"
        )));
    };
    let holds = Holds::of_names(&holds)
        .map_err(|why| undecodable(format!("task {id} holds what is no format: {why}")))?;
    Ok(StoredPage {
        from: ServedFrom {
            task_id: id,
            step_id: step_of(step)?,
            fetched_at_ms: read_ms(fetched_at_ms),
        },
        holds,
        record: record.0,
    })
}

/// Of `ids`, the tasks a kept row names as the task it was served from (`served_from`, by the index
/// `tasks_served_from_idx`), but the rows of `besides`.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn served(db: &Db, ids: &[TaskId], besides: &[TaskId]) -> Result<Vec<TaskId>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT DISTINCT served_from FROM tasks
  WHERE served_from = ANY($1) AND NOT (id = ANY($2))",
    )
    .bind(ids)
    .bind(besides)
    .fetch_all(db)
    .await?)
}

/// The tasks each of `ids` was served from (`served_from`), by task; a task served from none, or
/// with no row, is not named.
///
/// # Errors
/// [`Error`] when Postgres cannot be reached or the query fails.
pub async fn served_from(db: &Db, ids: &[TaskId]) -> Result<Vec<(TaskId, TaskId)>, Error> {
    Ok(sqlx::query_as(
        "SELECT id, served_from FROM tasks WHERE id = ANY($1) AND served_from IS NOT NULL",
    )
    .bind(ids)
    .fetch_all(db)
    .await?)
}

#[cfg(test)]
#[path = "../../tests/unit/records/tasks.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/live/records/tasks.rs"]
mod live;
