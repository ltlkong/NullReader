//! The tasks' records in memory ([`Records`]): each task's row as
//! Postgres keeps it (`todo`, then finished once: a finished row is not
//! written again), and a Postgres that cannot be reached.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use futures::stream::BoxStream;
use nr_shared::model::{ServedFrom, TaskId, TaskResult, TaskSpec};
use nr_shared::records::{Error, Finish, Stored};
use nr_shared::tasks::TaskSnapshot;
use nr_shared::tasks::cache::{self, StoredPage};

use crate::records::Records;

/// A task's row.
#[derive(Debug, Clone)]
enum Row {
    Todo,
    /// Finished: the task as its end wrote it, and the result it holds.
    Finished {
        written: Box<TaskSnapshot>,
        held: Box<TaskResult>,
    },
}

#[derive(Debug, Default)]
pub(crate) struct MemoryRecords {
    rows: Mutex<HashMap<TaskId, Row>>,
    /// Every call fails, as with Postgres not reached.
    down: Mutex<bool>,
}

impl MemoryRecords {
    /// From now on every call fails (`true`), or none does.
    pub(crate) fn down(&self, down: bool) {
        *self.down.lock().unwrap() = down;
    }

    /// The result Postgres holds of task `id`, once finished.
    pub(crate) fn held(&self, id: TaskId) -> Option<TaskResult> {
        match self.rows.lock().unwrap().get(&id)? {
            Row::Finished { held, .. } => Some((**held).clone()),
            Row::Todo => None,
        }
    }

    /// Whether task `id` has a row, finished or not.
    pub(crate) fn has(&self, id: TaskId) -> bool {
        self.rows.lock().unwrap().contains_key(&id)
    }

    /// The task as its end wrote it to Postgres, once finished.
    pub(crate) fn written(&self, id: TaskId) -> Option<TaskSnapshot> {
        match self.rows.lock().unwrap().get(&id)? {
            Row::Finished { written, .. } => Some((**written).clone()),
            Row::Todo => None,
        }
    }

    /// The task's row is finished with `held`, its end written by another (the worker's sweep) as
    /// `written`.
    pub(crate) fn finished_before(&self, written: TaskSnapshot, held: TaskResult) {
        let id = held.task_id();
        let row = Row::Finished {
            written: Box::new(written),
            held: Box::new(held),
        };
        self.rows.lock().unwrap().insert(id, row);
    }

    fn reached(&self) -> Result<(), Error> {
        if *self.down.lock().unwrap() {
            return Err(Error::from(sqlx::Error::PoolTimedOut));
        }
        Ok(())
    }
}

#[async_trait]
impl Records for MemoryRecords {
    async fn insert(&self, spec: &TaskSpec) -> Result<(), Error> {
        self.reached()?;
        self.rows.lock().unwrap().insert(spec.id, Row::Todo);
        Ok(())
    }

    async fn insert_all(&self, specs: &[TaskSpec]) -> Result<(), Error> {
        self.reached()?;
        let mut rows = self.rows.lock().unwrap();
        for spec in specs {
            rows.insert(spec.id, Row::Todo);
        }
        Ok(())
    }

    async fn finish(
        &self,
        snapshot: &TaskSnapshot,
        result: &TaskResult,
        _at_ms: u64,
    ) -> Result<Finish, Error> {
        self.reached()?;
        let mut rows = self.rows.lock().unwrap();
        let Some(row) = rows.get_mut(&result.task_id()) else {
            return Ok(Finish::NoRow);
        };
        Ok(match row {
            Row::Finished { held, .. } => Finish::Before((**held).clone()),
            Row::Todo => {
                *row = Row::Finished {
                    written: Box::new(snapshot.clone()),
                    held: Box::new(result.clone()),
                };
                Finish::Stored(result.clone())
            }
        })
    }

    async fn finished(&self, ids: &[TaskId]) -> Result<Vec<TaskResult>, Error> {
        self.reached()?;
        Ok(ids.iter().filter_map(|id| self.held(*id)).collect())
    }

    fn stored_pages<'a>(
        &'a self,
        key: &'a str,
        since_ms: u64,
    ) -> BoxStream<'a, Result<StoredPage, Error>> {
        if let Err(down) = self.reached() {
            return Box::pin(futures::stream::iter([Err(down)]));
        }
        // What each finished row says of the page it fetched, as `records::finish` writes it.
        let mut pages: Vec<StoredPage> = self
            .rows
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(id, row)| {
                let Row::Finished { written, held } = row else {
                    return None;
                };
                let fetched = cache::fetched(written, held)?;
                if fetched.key != key || fetched.fetched_at_ms < since_ms {
                    return None;
                }
                let record = written
                    .attempts
                    .iter()
                    .find(|a| a.step_id == fetched.step)?
                    .clone();
                Some(StoredPage {
                    from: ServedFrom {
                        task_id: *id,
                        step_id: fetched.step,
                        fetched_at_ms: fetched.fetched_at_ms,
                    },
                    holds: fetched.holds,
                    record,
                })
            })
            .collect();
        pages.sort_by_key(|page| std::cmp::Reverse(page.from.fetched_at_ms));
        Box::pin(futures::stream::iter(pages.into_iter().map(Ok)))
    }

    async fn find(&self, id: TaskId) -> Result<Option<Stored>, Error> {
        self.reached()?;
        Ok(self.rows.lock().unwrap().get(&id).map(|row| match row {
            Row::Todo => Stored::Todo,
            Row::Finished { held, .. } => Stored::Finished(held.clone()),
        }))
    }
}
