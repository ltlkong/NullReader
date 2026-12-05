//! The time a route is given.

use nr_shared::model::Format;

/// What a task keeps back of the time it has left for its parse.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept {
    /// The format whose parse's usual time it is.
    pub format: Format,
    /// That time (ms).
    pub ms: u64,
}

/// The time a route of a task is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TimeLeft<'a> {
    /// What the task has left (ms).
    pub task_ms: u64,
    /// What it keeps back for its parse; none when it needs none, or no parse of its formats was
    /// heard yet.
    pub kept: Option<&'a Kept>,
}

impl TimeLeft<'_> {
    /// The time a route is given (ms).
    pub(crate) fn route_ms(&self) -> u64 {
        self.task_ms
            .saturating_sub(self.kept.map_or(0, |kept| kept.ms))
    }

    /// What a step's note says of the time it is given, when the task keeps some back.
    pub(crate) fn given(&self) -> Option<String> {
        let kept = self.kept?;
        Some(format!(
            "given {} ms: the task's {} ms left less {} ms kept for its parse ({}'s usual)",
            self.route_ms(),
            self.task_ms,
            kept.ms,
            kept.format
        ))
    }
}

/// The time as a route is given it, after "the".
impl std::fmt::Display for TimeLeft<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.kept {
            None => write!(f, "{} ms the task has left", self.task_ms),
            Some(kept) => write!(
                f,
                "{} ms a route is given (the task's {} ms left less {} ms kept for its parse, \
                 {}'s usual)",
                self.route_ms(),
                self.task_ms,
                kept.ms,
                kept.format
            ),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/time.rs"]
mod tests;
