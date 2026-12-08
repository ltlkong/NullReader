//! The `results` section, shared: how long a finished task's row and files are kept. The worker
//! removes them then; the planner bounds how old a stored page a scrape takes by it.

use serde::Deserialize;

use super::{ConfigError, ConfigFile, Section};

/// A day, in ms.
const DAY_MS: u64 = 24 * 3_600_000;

/// The `results` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResultsSection {
    /// The days a finished task is kept (`keep_days`), at least 1.
    pub keep_days: u32,
}

impl Default for ResultsSection {
    fn default() -> Self {
        Self { keep_days: 7 }
    }
}

impl Section for ResultsSection {
    const NAME: &'static str = "results";
}

impl ResultsSection {
    /// The section in `file`, checked.
    ///
    /// # Errors
    /// [`ConfigError`] when it does not read, or keeps results for 0 days.
    pub fn load(file: &ConfigFile) -> Result<Self, ConfigError> {
        let results: Self = file.section()?;
        if results.keep_days == 0 {
            return Err(file.invalid("results.keep_days must be at least 1"));
        }
        Ok(results)
    }

    /// How long a finished task is kept, in ms.
    pub fn keep_ms(&self) -> u64 {
        u64::from(self.keep_days) * DAY_MS
    }
}
