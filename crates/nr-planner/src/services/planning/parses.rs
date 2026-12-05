//! The usual parse time per format, as heard by this planner, kept back from a route's time
//! ([`crate::services::choice::time`]) so a fetched page can still be parsed and delivered.

use std::collections::VecDeque;
use std::sync::Arc;

use dashmap::DashMap;
use nr_shared::model::Format;
use nr_shared::tasks::Parse;

use crate::services::choice::time::Kept;

/// How many of the latest parses that made a format its usual time is read from.
pub(crate) const KEPT: usize = 256;

/// The share of those parses, in tenths, its usual time is as long as or longer than.
const PERCENTILE_TENTHS: usize = 9;

/// The parses' times of each format, as this planner heard them.
#[derive(Debug, Clone, Default)]
pub(crate) struct ParseTimes {
    formats: Arc<DashMap<Format, Times>>,
}

/// One format's latest parses' times, and the usual time of them.
#[derive(Debug, Default)]
struct Times {
    /// The latest [`KEPT`], the oldest first (ms).
    latest: VecDeque<u64>,
    /// Their 90th percentile (ms).
    usual_ms: u64,
}

impl ParseTimes {
    /// Hear the parses of a task set to end: each that succeeded counts its time for every format
    /// it made.
    pub(crate) fn heard(&self, parses: &[Parse]) {
        for parse in parses {
            let Some(record) = parse.record.as_ref().filter(|r| r.ok()) else {
                continue;
            };
            let Some(ms) = record.duration_ms else {
                continue;
            };
            let mut made: Vec<&Format> = Vec::with_capacity(record.artifacts.len());
            for artifact in &record.artifacts {
                if !made.contains(&&artifact.format) {
                    made.push(&artifact.format);
                }
            }
            for format in made {
                self.formats.entry(format.clone()).or_default().add(ms);
            }
        }
    }

    /// What a task keeps back whose formats `parsed` a parser makes.
    pub(crate) fn kept<'a>(&self, parsed: impl IntoIterator<Item = &'a Format>) -> Option<Kept> {
        parsed
            .into_iter()
            .filter_map(|format| {
                let times = self.formats.get(format)?;
                Some(Kept {
                    format: format.clone(),
                    ms: times.usual_ms,
                })
            })
            .max_by_key(|kept| kept.ms)
    }
}

impl Times {
    /// One more parse of `ms`, the oldest of [`KEPT`] dropped, and the usual time read again.
    fn add(&mut self, ms: u64) {
        if self.latest.len() == KEPT {
            self.latest.pop_front();
        }
        self.latest.push_back(ms);
        let mut sorted: Vec<u64> = self.latest.iter().copied().collect();
        sorted.sort_unstable();
        // The nearest rank: the least time at least 90% of them take no longer than.
        let rank = (PERCENTILE_TENTHS * sorted.len()).div_ceil(10);
        self.usual_ms = sorted[rank - 1];
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/planning/parses.rs"]
mod tests;
