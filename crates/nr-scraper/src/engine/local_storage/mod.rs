//! A session's localStorage in a live page, the same way for both engines.

use std::collections::BTreeMap;

use serde::Deserialize;
use tokio::time::Instant;

use crate::engine::live::LivePage;
use crate::interfaces::ScrapeError;
use crate::interfaces::bundle::SessionBundle;

const SCRIPT: &str = include_str!("local_storage.js");

/// What the script in the main frame's current document recorded, with the document's origin.
const REPORT: &str = "[location.origin, globalThis.__nrLocalStorage ?? null]";

/// origin -> key -> value.
type Storage = BTreeMap<String, BTreeMap<String, String>>;

/// The localStorage a step's session brings.
pub(crate) struct LocalStorage<'a>(&'a Storage);

#[derive(Debug, Deserialize)]
struct Report {
    failed: Vec<NotSet>,
}

#[derive(Debug, Deserialize)]
struct NotSet {
    /// None: the document's storage could not be reached at all.
    key: Option<String>,
    why: String,
}

impl<'a> LocalStorage<'a> {
    /// The session's localStorage; none when it has no entries.
    pub(crate) fn of(session: Option<&'a SessionBundle>) -> Option<Self> {
        let storage = &session?.manifest.local_storage;
        (!storage.values().all(BTreeMap::is_empty)).then_some(Self(storage))
    }

    fn script(&self) -> String {
        let data = serde_json::to_string(self.0).expect("strings serialize");
        format!("({})({data});", SCRIPT.trim_end())
    }

    /// Put it into every document the page loads from now on.
    pub(crate) async fn plant<P: LivePage + ?Sized>(
        &self,
        page: &mut P,
    ) -> Result<(), ScrapeError> {
        page.add_world_script(&self.script())
            .await
            .map_err(|e| ScrapeError::engine("session localStorage: not planted", e))
    }

    /// Whether the page's current document has the session's storage, read back by `bound`.
    pub(crate) async fn check<P: LivePage + ?Sized>(
        &self,
        page: &P,
        bound: Instant,
    ) -> Result<(), ScrapeError> {
        let read = match tokio::time::timeout_at(bound, page.evaluate(REPORT)).await {
            Ok(Ok(read)) => read,
            Ok(Err(moved @ ScrapeError::Moved(_))) => return Err(moved),
            Ok(Err(e)) => {
                return Err(ScrapeError::engine(
                    "session localStorage: not read back",
                    e,
                ));
            }
            Err(_) => return Err(Self::failed("not read back: the page did not answer")),
        };
        self.verdict(read).map_err(Self::failed)
    }

    fn failed(why: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> ScrapeError {
        ScrapeError::engine("session localStorage", why)
    }

    /// The read-back of a document.
    fn verdict(&self, read: serde_json::Value) -> Result<(), String> {
        let (origin, report): (String, Option<Report>) =
            serde_json::from_value(read).map_err(|e| format!("not read back: {e}"))?;
        if self.0.get(&origin).is_none_or(BTreeMap::is_empty) {
            return Ok(());
        }
        let Some(report) = report else {
            return Err(format!("the storage script did not run in {origin}"));
        };
        match report.failed.first() {
            None => Ok(()),
            Some(NotSet { key: None, why }) => Err(format!(
                "the storage of {origin} could not be reached: {why}"
            )),
            Some(NotSet {
                key: Some(key),
                why,
            }) => Err(format!("entry `{key}` of {origin} not set: {why}")),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/local_storage/mod.rs"]
mod tests;
