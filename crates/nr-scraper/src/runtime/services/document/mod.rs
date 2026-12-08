//! What a scrape step makes of what it fetched, per the producer contract
//! ([`nr_shared::producer`]), with its share of formats from the plan (`Step::work`).

use bytes::Bytes;
use futures::FutureExt;
use futures::future::BoxFuture;
use nr_shared::model::{
    Artifact, Failure, FailureReason, Format, FormatSpec, NotMade, ScrapeJob, StoredDocument,
    StoredSheet, StoredSnapshot,
};
use nr_shared::producer::{Assignment, Declaration, OutputStore};
use nr_shared::tasks::StepStart;
use tokio::time::Instant;

use crate::actions::Snapshot;
use crate::content::{CONTENT, Content, Kind};
use crate::engine::{OutputFile, Sheet};
use crate::runtime::services::steps::draft::{Draft, millis};

#[derive(Clone)]
/// The judged reply, whole: its bytes, what it is and the charset it is written in, where known.
pub(crate) struct WholeDocument<'a> {
    pub bytes: Bytes,
    pub content: &'a Content,
    pub charset: Option<&'a str>,
}

/// What a step stored: the artifacts of its own share, the file its parses read, and the formats
/// asked that cannot be made of what came.
#[derive(Debug, Default)]
pub(crate) struct Delivered {
    /// One per format of its own share made.
    pub artifacts: Vec<Artifact>,
    /// The file its parsers are handed, with the snapshots its request's captures took.
    pub document: Option<StoredDocument>,
    /// The formats asked that cannot be made of the kind that came, each with why.
    pub not_made: Vec<NotMade>,
}

pub(crate) struct DocumentService {
    /// What this scraper declared.
    pub declaration: Declaration,
    pub output: OutputStore,
}

fn storage_failure(what: &str, err: impl std::fmt::Display) -> Failure {
    Failure::new(FailureReason::Storage, format!("{what}: {err}"))
}

type Job = BoxFuture<'static, Result<(Artifact, Instant), Failure>>;
type SnapshotJob = BoxFuture<'static, Result<(StoredSnapshot, Instant), Failure>>;
type SheetJob = BoxFuture<'static, Result<(StoredSheet, Instant), (String, String)>>;

impl DocumentService {
    /// Who makes each format the step's task requested.
    pub(crate) fn assign(job: &ScrapeJob, start: &StepStart) -> Result<Assignment, Failure> {
        let context = start
            .context(job.task_id, job.step_id)
            .map_err(|e| Failure::new(FailureReason::Canceled, e.to_string()))?;
        let work = context.step_work(job.step_id).cloned().ok_or_else(|| {
            Failure::internal(format!("step {} is not in its task's plan", job.step_id))
        })?;
        Ok(work)
    }

    /// Stores the step's files per `work`, all at once: the style sheets its page links to beside
    /// the document stored for its parses, a sheet not stored left out and noted.
    #[expect(
        clippy::too_many_arguments,
        reason = "a step's files, each its own: no group of them travels together"
    )]
    pub(crate) async fn deliver(
        &self,
        job: &ScrapeJob,
        work: &Assignment,
        document: WholeDocument<'_>,
        files: Vec<OutputFile>,
        snapshots: Vec<Snapshot>,
        sheets: Vec<Sheet>,
        draft: &mut Draft,
    ) -> Result<Delivered, Failure> {
        let WholeDocument {
            bytes: document,
            content,
            charset,
        } = document;
        let kind = content.kind.declared();
        let page = content.kind == Kind::Html;
        let mut not_made = Vec::new();
        let started = Instant::now();
        let mut jobs: Vec<Job> = Vec::new();
        for format in &work.own {
            if *format == CONTENT.format {
                jobs.push(self.store_as(job, content.spec(), document.clone()));
                continue;
            }
            // What the engine makes of a page is made of a page alone.
            if !page {
                not_made.push(NotMade {
                    format: format.clone(),
                    why: format!(
                        "{}, which is no page to make {format} of",
                        content.described()
                    ),
                });
                continue;
            }
            let data = files
                .iter()
                .find(|f| &f.format == format)
                .map(|f| f.data.clone())
                .ok_or_else(|| {
                    Failure::new(
                        FailureReason::Engine,
                        format!("engine did not produce {}", format.as_str()),
                    )
                })?;
            jobs.push(self.store(job, format, data));
        }
        let parses = work.of_kind(&kind).count() > 0;
        for format in work.formats() {
            let made = work.own.contains(&format)
                || work.of_kind(&kind).any(|c| c.formats.contains(&format));
            if !made {
                not_made.push(NotMade {
                    why: format!(
                        "{}, and no parser makes {format} of {kind}",
                        content.described()
                    ),
                    format,
                });
            }
        }
        // Stored for its parses alone when `content` is not asked.
        let asked = work.own.contains(&CONTENT.format);
        if parses && !asked {
            jobs.push(self.store_as(job, content.spec(), document.clone()));
        }
        // Read by the parses alone, beside their document.
        let snapshot_jobs: Vec<SnapshotJob> = if parses {
            snapshots
                .into_iter()
                .enumerate()
                .map(|(index, snapshot)| self.store_snapshot(job, index, snapshot))
                .collect()
        } else {
            Vec::new()
        };

        // Read by the parses that read how the page looks, beside their document.
        let sheet_jobs: Vec<SheetJob> = if parses {
            sheets
                .into_iter()
                .enumerate()
                .map(|(index, sheet)| self.store_sheet(job, index, sheet))
                .collect()
        } else {
            Vec::new()
        };

        let (results, snapshot_results, sheet_results) = futures::future::join3(
            futures::future::join_all(jobs),
            futures::future::join_all(snapshot_jobs),
            futures::future::join_all(sheet_jobs),
        )
        .await;
        let mut stored = Vec::with_capacity(results.len());
        let mut stored_snapshots = Vec::with_capacity(snapshot_results.len());
        let mut stored_by: Option<Instant> = None;
        let mut first_failure = None;
        for result in results {
            match result {
                Ok((artifact, at)) => {
                    stored_by = stored_by.max(Some(at));
                    stored.push(artifact);
                }
                Err(failure) => {
                    first_failure.get_or_insert(failure);
                }
            }
        }
        for result in snapshot_results {
            match result {
                Ok((snapshot, at)) => {
                    stored_by = stored_by.max(Some(at));
                    stored_snapshots.push(snapshot);
                }
                Err(failure) => {
                    first_failure.get_or_insert(failure);
                }
            }
        }
        // A sheet not stored is left out: the step never fails for one.
        let mut stored_sheets = Vec::with_capacity(sheet_results.len());
        for result in sheet_results {
            match result {
                Ok((sheet, at)) => {
                    stored_by = stored_by.max(Some(at));
                    stored_sheets.push(sheet);
                }
                Err((url, why)) => draft
                    .notes
                    .note(format!("style sheet {url} left out: not stored: {why}")),
            }
        }
        draft.timings.store_ms = stored_by.map(|at| millis(at.saturating_duration_since(started)));
        if let Some(failure) = first_failure {
            return Err(failure);
        }
        let document = parses
            .then(|| stored.iter().find(|a| a.format == CONTENT.format))
            .flatten()
            .map(|artifact| StoredDocument {
                storage_key: artifact.storage_key.clone(),
                size: artifact.size,
                charset: charset.map(str::to_string),
                content: kind,
                snapshots: stored_snapshots,
                sheets: stored_sheets,
            });
        // The file stored for the parses alone is no artifact of the step's.
        stored.retain(|a| work.own.contains(&a.format));
        Ok(Delivered {
            artifacts: stored,
            document,
            not_made,
        })
    }

    /// Store the `index`th snapshot the step's captures took, the standard way, under a key of the
    /// step's ([`OutputStore::store_snapshot`]).
    fn store_snapshot(&self, job: &ScrapeJob, index: usize, snapshot: Snapshot) -> SnapshotJob {
        let output = self.output.clone();
        let (task, step) = (job.task_id, job.step_id);
        async move {
            output
                .store_snapshot(task, step, index, &snapshot.name, snapshot.html)
                .await
                .map(|stored| (stored, Instant::now()))
                .map_err(|e| storage_failure(&format!("store the snapshot {:?}", snapshot.name), e))
        }
        .boxed()
    }

    /// Store the `index`th style sheet the step read of its page, the standard way, under a key of
    /// the step's ([`OutputStore::store_sheet`]); one not stored is its address and why.
    fn store_sheet(&self, job: &ScrapeJob, index: usize, sheet: Sheet) -> SheetJob {
        let output = self.output.clone();
        let (task, step) = (job.task_id, job.step_id);
        async move {
            output
                .store_sheet(task, step, index, &sheet.url, sheet.body)
                .await
                .map(|stored| (stored, Instant::now()))
                .map_err(|e| (sheet.url, nr_shared::error::chain(&e).to_string()))
        }
        .boxed()
    }

    /// Store a file this scraper makes, the standard way, as it declared the file's format.
    fn store(&self, job: &ScrapeJob, format: &Format, data: Bytes) -> Job {
        let Some(spec) = self.declaration.output(format).cloned() else {
            let failure = Failure::new(
                FailureReason::Engine,
                format!("{format} is not an output this scraper declared"),
            );
            return async move { Err(failure) }.boxed();
        };
        self.store_as(job, spec, data)
    }

    /// Store `data` the standard way, as `spec` says of its file.
    fn store_as(&self, job: &ScrapeJob, spec: FormatSpec, data: Bytes) -> Job {
        let output = self.output.clone();
        let (task, step) = (job.task_id, job.step_id);
        async move {
            let body = futures::stream::once(async move { Ok::<_, std::io::Error>(data) });
            output
                .store(task, step, &spec, body)
                .await
                .map(|artifact| (artifact, Instant::now()))
                .map_err(|e| storage_failure(&format!("store {}", spec.format), e))
        }
        .boxed()
    }
}
