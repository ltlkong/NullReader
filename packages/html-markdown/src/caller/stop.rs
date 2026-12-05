//! Whether the conversion is to stop.

use std::cell::Cell;
use std::fmt;

/// The steps of a walk between two askings.
const STEPS_BETWEEN_ASKINGS: u32 = 256;

/// A conversion told to stop before it ended ([`crate::Options::stop`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Stopped;

impl fmt::Display for Stopped {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the conversion was told to stop")
    }
}

impl std::error::Error for Stopped {}

/// The caller's say on stopping, as one conversion asks it.
pub(crate) struct Stop<'a> {
    asked: Option<&'a dyn Fn() -> bool>,
    /// The steps walked since it was last asked.
    steps: Cell<u32>,
}

impl<'a> Stop<'a> {
    /// The caller's say, `asked`; none: the conversion runs to its end.
    pub(crate) fn new(asked: Option<&'a dyn Fn() -> bool>) -> Self {
        Self {
            asked,
            steps: Cell::new(0),
        }
    }

    /// Between two phases: asked now.
    pub(crate) fn now(&self) -> Result<(), Stopped> {
        match self.asked {
            Some(stop) if stop() => Err(Stopped),
            _ => Ok(()),
        }
    }

    /// A step of a walk: asked once every [`STEPS_BETWEEN_ASKINGS`] steps.
    pub(crate) fn step(&self) -> Result<(), Stopped> {
        if self.asked.is_none() {
            return Ok(());
        }
        let steps = self.steps.get() + 1;
        if steps < STEPS_BETWEEN_ASKINGS {
            self.steps.set(steps);
            return Ok(());
        }
        self.steps.set(0);
        self.now()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/caller/stop.rs"]
mod tests;
