//! A task as `POST /v1/scrape`, `POST /v1/crawl`, `POST /v1/map`, `POST /v1/search`,
//! `POST /v1/batch/scrape` and `GET /v1/tasks/{id}` answer it.

use serde::{Deserialize, Serialize};

use crate::model::{
    Artifact, BatchPage, Blame, CheckId, CrawlPage, Failure, FailureReason, Format, NotMade,
    ScraperKind, ServedFrom, TaskEnd, TaskId, TaskResult, TaskStatus, TaskType, WaitedOn,
};

/// A task as the caller sees it: its status, and once it is finished its artifacts or why it
/// failed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TaskView {
    /// Id of the task; use it with `GET /v1/tasks/{id}`.
    #[cfg_attr(feature = "openapi", schema(value_type = uuid::Uuid))]
    pub task_id: TaskId,
    /// Where the task stands: `todo`, `running`, `success` or `failed`.
    pub status: TaskStatus,
    /// The scraper that produced the artifacts.
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub scraper: Option<ScraperKind>,
    /// From the task's creation until it finished (its result was stored), for a finished task.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_ms: Option<u64>,
    /// The task's results, one per requested format, as storage keys (a map's, its one list,
    /// `map`).
    pub artifacts: Vec<ArtifactView>,
    /// A finished crawl's pages, in the order they ended, each with its artifacts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pages: Vec<PageView>,
    /// The formats asked for that the page could not be made into, each with why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_made: Vec<NotMade>,
    /// When its page came from the cache: the earlier task and step whose stored page it took, and
    /// when that step fetched it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub served_from: Option<ServedFrom>,
    /// Why the task failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<FailureView>,
    /// How the task came to end failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<TaskEnd>,
    /// A finished batch's pages, one per address of its request, in its order, each as
    /// `GET /v1/tasks/{id}` answers its own task (a page still open when the batch ended, as it
    /// stood then: `running`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "openapi", schema(no_recursion))]
    pub results: Vec<TaskView>,
}

impl TaskView {
    /// A task without a result yet.
    pub fn pending(task_id: TaskId, status: TaskStatus) -> Self {
        Self {
            task_id,
            status,
            scraper: None,
            total_ms: None,
            artifacts: Vec::new(),
            pages: Vec::new(),
            not_made: Vec::new(),
            served_from: None,
            error: None,
            ended: None,
            results: Vec::new(),
        }
    }

    /// A finished task.
    pub fn finished(result: TaskResult) -> Self {
        match result {
            TaskResult::Success {
                task_id,
                total_ms,
                artifacts,
                scraper: kind,
                pages,
                not_made,
                results,
                served_from,
            } => Self {
                scraper: kind,
                total_ms: Some(total_ms),
                artifacts: artifacts.into_iter().map(ArtifactView::from).collect(),
                pages: pages.into_iter().map(PageView::from).collect(),
                not_made,
                served_from,
                results: results.into_iter().map(Self::of_page).collect(),
                ..Self::pending(task_id, TaskStatus::Success)
            },
            TaskResult::Failed {
                task_id,
                total_ms,
                cause,
                ended,
                results,
            } => Self {
                total_ms: Some(total_ms),
                error: Some(FailureView::from(cause)),
                ended: Some(ended),
                results: results.into_iter().map(Self::of_page).collect(),
                ..Self::pending(task_id, TaskStatus::Failed)
            },
        }
    }

    /// A batch's page: its task as finished, or one still open when the batch ended.
    fn of_page(page: BatchPage) -> Self {
        match page.result {
            Some(result) => Self::finished(result),
            None => Self::pending(page.task_id, TaskStatus::Running),
        }
    }

    /// The artifact of `format`, if the task produced one.
    pub fn artifact(&self, format: &Format) -> Option<&ArtifactView> {
        self.artifacts.iter().find(|a| &a.format == format)
    }
}

/// A task as `GET /v1/tasks` lists it: what its row holds, without its artifacts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct TaskSummary {
    /// Id of the task; use it with `GET /v1/tasks/{id}`.
    #[cfg_attr(feature = "openapi", schema(value_type = uuid::Uuid))]
    pub task_id: TaskId,
    /// What the task is: `scrape`, `crawl`, `map`, `search`, `batch` or `parse`.
    #[serde(rename = "type")]
    pub task_type: TaskType,
    /// The URL as the request sent it; null for a parse, which has none.
    pub url: Option<String>,
    /// The crawl, the map, the search or the batch the task is a page of.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", schema(value_type = Option<uuid::Uuid>))]
    pub parent_id: Option<TaskId>,
    /// Where the task stands: `todo`, `running`, `success` or `failed`,
    /// told as `GET /v1/tasks/{id}` tells it.
    pub status: TaskStatus,
    /// When the task was accepted, unix milliseconds (UTC).
    pub created_at_ms: u64,
    /// When the finished task was recorded, unix milliseconds (UTC).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    /// From the task's creation until it finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_ms: Option<u64>,
    /// Why the task failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<FailureView>,
    /// How the task came to end failed, as [`TaskView::ended`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended: Option<TaskEnd>,
}

/// An artifact as the caller sees it: where to fetch it and what it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ArtifactView {
    /// The requested format it is.
    pub format: Format,
    /// Key to fetch the content with `GET /v1/blobs/{storage_key}`.
    #[cfg_attr(feature = "openapi", schema(example = "a/20261129/t/0/text-a.txt"))]
    pub storage_key: String,
    /// Size of the content in bytes.
    pub size: u64,
    /// Media type of the content.
    #[cfg_attr(feature = "openapi", schema(example = "text/plain; charset=utf-8"))]
    pub content_type: String,
}

impl From<Artifact> for ArtifactView {
    fn from(a: Artifact) -> Self {
        Self {
            format: a.format,
            storage_key: a.storage_key,
            size: a.size,
            content_type: a.content_type,
        }
    }
}

/// A page a crawl collected, as the caller sees it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct PageView {
    /// The page's own task (`GET /v1/tasks/{id}` reads it).
    #[cfg_attr(feature = "openapi", schema(value_type = uuid::Uuid))]
    pub task_id: TaskId,
    /// Its address as asked.
    pub url: String,
    /// The address it replied at.
    pub replied_url: String,
    /// Its results, one per requested format, as storage keys.
    pub artifacts: Vec<ArtifactView>,
}

impl From<CrawlPage> for PageView {
    fn from(p: CrawlPage) -> Self {
        Self {
            task_id: p.task_id,
            url: p.url,
            replied_url: p.replied_url,
            artifacts: p.artifacts.into_iter().map(ArtifactView::from).collect(),
        }
    }
}

/// The failure as the step that failed (or the service that ended the task) recorded it, unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct FailureView {
    /// Human-readable explanation.
    pub message: String,
    /// Why the task failed.
    pub reason: FailureReason,
    /// Whom the failure is held against, as its reason says.
    pub blame: Blame,
    /// The vendor a challenge, block or rate limit came through, when the detection rules name one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// The kind of check a challenge was.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckId>,
    /// What the task or step was waiting on when its time ran out or it was given up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waited_on: Option<WaitedOn>,
}

impl From<Failure> for FailureView {
    fn from(f: Failure) -> Self {
        Self {
            message: f.message,
            reason: f.reason,
            blame: f.reason.blame(),
            vendor: f.vendor,
            check: f.check.map(|c| *c),
            waited_on: f.waited_on.map(|on| *on),
        }
    }
}
