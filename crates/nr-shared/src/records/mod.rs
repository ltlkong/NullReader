//! The tasks' Postgres records, beside task management ([`crate::tasks`]):
//! the only module with their SQL, and every service's pool ([`connect`]).
//!
//! A task gets exactly two writes, both the planner's: creation ([`insert`],
//! `todo`; children via [`insert_all`]) and end ([`finish`], copying Valkey
//! data as `success` or `failed`). The worker's sweep ([`earliest_deadline`],
//! [`unfinished`]) uses [`finish`] or [`finish_lost`]. A finish that finds
//! no row is a broken invariant ([`Finish::answer`]). Times come from the
//! writer's clock. The state machine is `todo` -> `success | failed`, once
//! (`migrations/`); rows map to state via `tasks::result_of`. `GET /v1/tasks`
//! uses [`newest`]. The worker migrates ([`migrator`],
//! [`connect_and_migrate`]) and removes expired rows with their children
//! ([`expired`], [`delete`], [`children`]).
//!
//! Requires the `postgres` feature (planner, worker).

mod error;
pub mod state;
mod tasks;

pub use error::Error;
pub use tasks::{
    Finish, Listed, Stored, StoredTask, children, delete, earliest_deadline, expired, find,
    find_detail, finish, finish_lost, finished, insert, insert_all, kept, newest, oldest_finished,
    served, served_from, stored_pages, unfinished,
};

use std::time::Duration;

use sqlx::migrate::Migrator;
use tokio_util::sync::CancellationToken;

use crate::machine::Machine;
use crate::retry::{self, Backoff, Bound};

/// A service's pool of Postgres connections.
pub type Db = sqlx::PgPool;

/// Connections kept open while idle, so a task's write does not wait for one to be opened after a
/// quiet spell.
const KEEP_OPEN: u32 = 4;

/// How long a write or read waits for a connection of the pool.
const ACQUIRE_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);

/// The connections a service's pool may open: a connection a core, at least two.
pub fn connections(machine: &Machine) -> u32 {
    u32::try_from(machine.cores().max(2)).unwrap_or(u32::MAX)
}

/// A pool of at most `connections`.
///
/// # Errors
/// [`Error::Failed`] when `url` is not a Postgres address sqlx can read.
pub fn connect(url: &str, connections: u32) -> Result<Db, Error> {
    let keep = KEEP_OPEN.min(connections);
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(connections)
        .min_connections(keep)
        .acquire_timeout(ACQUIRE_WITHIN)
        .connect_lazy(url)?;
    warm(&pool, keep);
    Ok(pool)
}

/// Open the pool's kept connections in the background: a lazy pool opens none until asked.
fn warm(db: &Db, n: u32) {
    let db = db.clone();
    tokio::spawn(async move {
        let opened = futures::future::join_all((0..n).map(|_| db.acquire())).await;
        if let Some(Err(err)) = opened.iter().find(|c| c.is_err()) {
            tracing::debug!(error = %crate::error::chain(err), "Postgres connections not opened ahead of use");
        }
    });
}

/// The tasks' one schema, which the worker applies at its start ([`connect_and_migrate`]).
pub fn migrator() -> Migrator {
    sqlx::migrate!("./migrations")
}

/// The waits between tries of reaching Postgres at start: 1 s doubling up to 30 s, jittered.
const REACH_AGAIN: Backoff = Backoff::new(Duration::from_secs(1), Duration::from_secs(30));

/// A service's pool ([`connect`]) once Postgres answers, with `migrations` applied.
///
/// # Errors
/// [`StartError`] when `url` cannot be read, or a migration fails or no longer matches its file.
pub async fn connect_and_migrate(
    url: &str,
    connections: u32,
    migrations: &Migrator,
    shutdown: &CancellationToken,
) -> Result<Option<Db>, StartError> {
    let db = connect(url, connections).map_err(|err| StartError {
        what: "the postgres address does not read",
        source: err.into(),
    })?;
    let reached = retry::until(
        REACH_AGAIN,
        Bound::Shutdown(shutdown),
        "reaching postgres",
        || async {
            db.acquire()
                .await
                .map(drop)
                .map_err(|err| Box::<dyn std::error::Error + Send + Sync>::from(Error::from(err)))
        },
    )
    .await;
    if reached.is_err() {
        return Ok(None);
    }
    migrations.run(&db).await.map_err(|err| StartError {
        what: "the migrations were refused",
        source: err.into(),
    })?;
    Ok(Some(db))
}

/// Why a service's Postgres was not readied ([`connect_and_migrate`]).
#[derive(Debug, thiserror::Error)]
#[error("{what}")]
pub struct StartError {
    what: &'static str,
    #[source]
    source: Box<dyn std::error::Error + Send + Sync>,
}

/// A scratch database for the live tests.
#[cfg(test)]
#[path = "../../tests/support/records/scratch.rs"]
pub(crate) mod scratch;

#[cfg(test)]
#[path = "../../tests/unit/records/mod.rs"]
mod tests;
