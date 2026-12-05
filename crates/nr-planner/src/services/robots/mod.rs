//! A crawl's robots.txt handling, unless `ignore_robots`.

use std::sync::{Arc, OnceLock};

use nr_shared::model::{Failure, FailureReason};
use serde::{Deserialize, Serialize};
use texting_robots::Robot;
use url::Url;

use crate::services::addresses::{Addr, Writing};
use crate::services::sitemaps::{FileEnd, FileRead};

/// The group of rules a crawl keeps to.
const AGENT: &str = "*";

/// Why a crawl whose start address its site's robots.txt disallows fails.
pub(crate) const START_DISALLOWED: &str =
    "the start page was not collected: robots.txt disallows it";

/// What a crawl that keeps to its site's robots.txt holds of it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Robots {
    /// The robots.txt of the start address's origin, as asked.
    pub file: Addr,
    /// How it ended; none while it is out.
    ended: Option<Ended>,
    /// Its rules, compiled the first time an address is asked of them in a turn (never kept).
    #[serde(skip)]
    rules: Compiled,
}

impl PartialEq for Robots {
    fn eq(&self, other: &Self) -> bool {
        self.file == other.file && self.ended == other.ended
    }
}

/// How the robots.txt ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Ended {
    /// Read: its text (none when the reading gave none) and the sitemaps it names.
    Read {
        text: Option<String>,
        sitemaps: Vec<String>,
    },
    /// Its child failed.
    Failed(Failure),
}

/// The rules of a robots.txt's text, compiled once.
#[derive(Clone, Default)]
struct Compiled(Arc<OnceLock<Option<Robot>>>);

impl std::fmt::Debug for Compiled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Compiled").finish_non_exhaustive()
    }
}

impl Robots {
    /// The robots.txt of `start`'s origin, to ask first; none when it is no address to ask.
    pub(crate) fn begin(start: &Url, writing: &Writing<'_>) -> Option<Self> {
        let url = start.join("/robots.txt").ok()?;
        Some(Self {
            file: writing.of(url.as_str())?.addr,
            ended: None,
            rules: Compiled::default(),
        })
    }

    /// Whether it was asked and has not ended.
    pub(crate) fn is_out(&self) -> bool {
        self.ended.is_none()
    }

    /// Takes how it ended: what the sitemap reading gave of it, or why it failed.
    pub(crate) fn take(&mut self, end: &FileEnd) -> Option<String> {
        self.ended = Some(match end {
            FileEnd::Read(read) => Ended::Read {
                text: read.robots.clone(),
                sitemaps: read.sitemaps.clone(),
            },
            FileEnd::Failed(failure) => Ended::Failed(failure.clone()),
        });
        let compiled = self.parse();
        let note = match &compiled {
            Some(Err(why)) => Some(format!(
                "{}: its rules do not parse, so every address is allowed: {why}",
                self.file.url
            )),
            _ => None,
        };
        self.rules = Compiled::default();
        // The cell was made just now: it takes what was compiled.
        let _ = self.rules.0.set(compiled.and_then(Result::ok));
        note
    }

    /// How it ended, as the sitemaps' walk takes a file.
    pub(crate) fn end(&self) -> Option<FileEnd> {
        Some(match self.ended.as_ref()? {
            Ended::Read { sitemaps, .. } => FileEnd::Read(FileRead {
                sitemaps: sitemaps.clone(),
                urls: Vec::new(),
                robots: None,
            }),
            Ended::Failed(failure) => FileEnd::Failed(failure.clone()),
        })
    }

    /// Whether its rules for every crawler allow `url`, by its path and query.
    pub(crate) fn allows(&self, url: &Url) -> bool {
        let Some(robot) = self.rules.0.get_or_init(|| self.compile()) else {
            return true;
        };
        let mut asked = url.clone();
        asked.set_fragment(None);
        robot.allowed(asked.as_str())
    }

    /// Its `Crawl-delay` for every crawler, in ms.
    pub(crate) fn delay_ms(&self) -> Option<u64> {
        let seconds = self
            .rules
            .0
            .get_or_init(|| self.compile())
            .as_ref()?
            .delay?;
        let ms = (f64::from(seconds) * 1_000.0).round();
        (ms.is_finite() && ms >= 1.0).then_some(ms as u64)
    }

    /// Its rules for every crawler, as a later turn compiles them again.
    fn compile(&self) -> Option<Robot> {
        self.parse()?.ok()
    }

    /// Its rules for every crawler, or why its text does not parse; none for a text not read.
    fn parse(&self) -> Option<Result<Robot, String>> {
        match self.ended.as_ref()? {
            Ended::Read {
                text: Some(text), ..
            } => Some(Robot::new(AGENT, text.as_bytes()).map_err(|err| format!("{err:#}"))),
            Ended::Read { text: None, .. } | Ended::Failed(_) => None,
        }
    }
}

/// A crawl's failure when its site's robots.txt disallows its start address.
pub(crate) fn start_disallowed() -> Failure {
    Failure::new(FailureReason::Disallowed, START_DISALLOWED)
}

#[cfg(test)]
#[path = "../../../tests/unit/services/robots/mod.rs"]
mod tests;
