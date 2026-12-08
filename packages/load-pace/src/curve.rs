//! How a capacity moves each second. Pure.
//!
//! Under [`TARGET`] it grows by a share of itself, scaled by the square of how far under target
//! the worse of smoothed and current lateness is. Over target it falls in proportion, at most
//! [`MOST_FALL`]. It only grows when used, and stays between one and its ceiling.

use std::time::Duration;

/// Where the smoothed lateness of work is held: half of [`LIMIT`], so the capacity settles with
/// room.
pub const TARGET: Duration = Duration::from_millis(50);

/// The most a capacity grows in one second, as a share of itself, when nothing waits. Growth slows
/// as lateness nears [`TARGET`].
pub const MOST_GROWTH: f64 = 1.0;

/// The most a capacity falls in one second, as a share of itself: gentler than growth, so it
/// settles instead of swinging.
pub const MOST_FALL: f64 = 0.1;

/// Work this late strains the process: an event loop 100 ms late makes everything wait that long.
/// A saturated CPU counts as this late.
const LIMIT: Duration = Duration::from_millis(100);

/// The weight a new second's lateness has in the smoothed one (about three seconds of memory).
const SMOOTHING: f64 = 0.3;

/// Less than this share of its memory free and the process gives up the whole step at once: the
/// next page could push it into swap or an out-of-memory kill.
const MEMORY_RESERVE: f64 = 0.1;

/// More than this share of the CPU the process's work runs on used, its processes and the tools it
/// drives wait for it, so their scripts run late.
const CPU_LIMIT: f64 = 0.9;

/// What a second showed of the process.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sample {
    /// How late its work ran: the most of what was measured.
    pub late: Duration,
    /// The share of its memory free to it (0 to 1), when it was read.
    pub memory_free: Option<f64>,
    /// The share of the CPU its work runs on that was used (the busier of its container and the
    /// machine), when it was read.
    pub cpu: Option<f64>,
}

/// Where a capacity stands on the curve: its value and the smoothed lateness of work.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pace {
    value: f64,
    /// The smoothed lateness, ms.
    smoothed: f64,
    ceiling: Option<usize>,
}

impl Pace {
    /// A capacity of `at` (at least one, at most `ceiling`), nothing yet measured late.
    pub fn starting(at: usize, ceiling: Option<usize>) -> Self {
        let ceiling = ceiling.map(|most| most.max(1));
        let value = at.clamp(1, ceiling.unwrap_or(usize::MAX)) as f64;
        Self {
            value,
            smoothed: 0.0,
            ceiling,
        }
    }

    /// The capacity: its value rounded, at least one.
    pub fn capacity(&self) -> usize {
        (self.value.round() as usize).max(1)
    }

    /// The most it may reach, when it has a ceiling.
    pub fn ceiling(&self) -> Option<usize> {
        self.ceiling
    }

    /// How late work runs, smoothed.
    pub fn smoothed(&self) -> Duration {
        Duration::from_secs_f64(self.smoothed / 1000.0)
    }

    /// Where it stands after a second that showed `sample`, `peak` pieces of work having run at
    /// once at most in it.
    #[must_use]
    pub fn next(self, sample: &Sample, peak: usize) -> Self {
        let late = if sample.cpu.is_some_and(|used| used > CPU_LIMIT) {
            sample.late.max(LIMIT)
        } else {
            sample.late
        };
        let smoothed = self.smoothed + SMOOTHING * (ms(late) - self.smoothed);
        let target = ms(TARGET);
        let now = smoothed.max(ms(late));
        let step = if sample.memory_free.is_some_and(|free| free < MEMORY_RESERVE) {
            -MOST_FALL
        } else if now < target {
            if peak < self.capacity() {
                0.0
            } else {
                MOST_GROWTH * ((target - now) / target).powi(2)
            }
        } else if smoothed > target {
            (MOST_FALL * (target - smoothed) / target).max(-MOST_FALL)
        } else {
            0.0
        };
        let most = self.ceiling.map_or(f64::MAX, |most| most as f64);
        Self {
            value: (self.value * (1.0 + step)).clamp(1.0, most),
            smoothed,
            ceiling: self.ceiling,
        }
    }
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

#[cfg(test)]
#[path = "../tests/unit/curve.rs"]
mod tests;
