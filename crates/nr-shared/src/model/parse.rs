use serde::{Deserialize, Serialize};

use super::{Artifact, ContentKind, Failure, Format, StepId, StoredSheet, StoredSnapshot, TaskId};

/// A parse a step's win set: one parser's share of the winning step's document (its plan's
/// `Step::work`), kept in the task and set in the parser's pool (`pool::parses`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParseSpec {
    /// The task.
    pub task_id: TaskId,
    /// The step that won the task and stored the document.
    pub step_id: StepId,
    /// The parser type, as it registered: whose pool the parse is set in.
    pub parser: String,
    /// The kind of file it is handed: the step's `content`, as its reply is
    /// (`Conversion::content`).
    #[serde(rename = "kind")]
    pub content: ContentKind,
    /// The page's address after redirects, which relative links resolve against; none for a file
    /// uploaded to be parsed, which has no address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The key the document is stored under, by which the parser reads it.
    pub storage_key: String,
    /// The charset the document is written in, where known (the step's
    /// [`super::StoredDocument::charset`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charset: Option<String>,
    /// The requested formats it makes of the document.
    pub formats: Vec<Format>,
    /// When it ends at the latest (unix ms): its task's deadline.
    pub deadline_at_ms: u64,
    /// The snapshots the request's captures took of the page (the step's
    /// [`super::StoredDocument::snapshots`]), read with the document for the selectors that name
    /// them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub snapshots: Vec<StoredSnapshot>,
    /// The style sheets the page links to (the step's [`super::StoredDocument::sheets`]), read
    /// with the document by a parser that reads how the page looks.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sheets: Vec<StoredSheet>,
}

/// What a parse did: its parser's report (the first one kept).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParseRecord {
    /// The step whose document it parsed.
    pub step_id: StepId,
    /// The parser type.
    pub parser: String,
    /// The parser instance that ran it (its registry id).
    pub instance: String,
    /// What it made and stored, one per format asked of it when it succeeded.
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
    /// From its parser's claim until the worker confirmed its last output.
    pub duration_ms: u64,
    /// Why it failed; none when it made every format asked of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<Failure>,
}

impl ParseRecord {
    /// Succeeded: it ended with no failure.
    pub fn ok(&self) -> bool {
        self.failure.is_none()
    }
}
