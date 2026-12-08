//! The one clock all processes read ([`Clock`]), passed down from [`crate::stores::Stores`] so
//! tests set it once, with the ids made of its time ([`id_at`]); and waiting for the earliest of a
//! holding's entries to expire, one way ([`until_or_told`]).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::{DateTime, NaiveDate, NaiveTime};
use tokio::sync::Notify;

/// A day, in ms.
pub const DAY_MS: u64 = 86_400_000;

/// The UTC day `ms` (unix ms) is in: days since the epoch.
pub fn day_of(ms: u64) -> u64 {
    ms / DAY_MS
}

/// When `day` ([`day_of`]) starts (unix ms).
pub fn day_start_ms(day: u64) -> u64 {
    day * DAY_MS
}

/// `day` ([`day_of`]) as a storage key names it: `yyyymmdd`.
pub fn day_name(day: u64) -> String {
    let start = i64::try_from(day_start_ms(day))
        .ok()
        .and_then(DateTime::from_timestamp_millis)
        .unwrap_or_else(|| panic!("day {day} is past the times chrono holds"));
    start.format("%Y%m%d").to_string()
}

/// The day ([`day_of`]) a storage key's `yyyymmdd` names; none for any other text.
pub fn day_named(name: &str) -> Option<u64> {
    let date = NaiveDate::parse_from_str(name, "%Y%m%d").ok()?;
    let ms = u64::try_from(date.and_time(NaiveTime::MIN).and_utc().timestamp_millis()).ok()?;
    let day = day_of(ms);
    (day_name(day) == name).then_some(day)
}

/// The time in unix milliseconds.
#[derive(Debug, Clone, Copy)]
pub enum Clock {
    /// The wall clock.
    Wall,
    /// A test's clock, moving with tokio's time ([`Clock::simulated`]).
    Simulated {
        /// What it read when it was made (unix ms).
        base_ms: u64,
        /// When it was made, on tokio's clock.
        start: tokio::time::Instant,
    },
}

impl Clock {
    /// A clock that reads `base_ms` now and moves with tokio's time.
    pub fn simulated(base_ms: u64) -> Self {
        Self::Simulated {
            base_ms,
            start: tokio::time::Instant::now(),
        }
    }

    /// The time now, in unix ms.
    #[expect(
        clippy::disallowed_methods,
        reason = "the one clock: the one place that reads the wall clock"
    )]
    pub fn now_ms(&self) -> u64 {
        match self {
            Clock::Wall => SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as u64),
            Clock::Simulated { base_ms, start } => base_ms + start.elapsed().as_millis() as u64,
        }
    }

    /// What is left until `deadline_at_ms`, now.
    pub fn remaining(&self, deadline_at_ms: u64) -> Duration {
        Duration::from_millis(deadline_at_ms.saturating_sub(self.now_ms()))
    }

    /// A new id made now: a UUID v7 of this clock's time ([`id_at`]).
    pub fn new_id(&self) -> uuid::Uuid {
        id_at(self.now_ms())
    }

    /// Sleep until this clock reads `at_ms`.
    pub async fn sleep_until_ms(&self, at_ms: u64) {
        tokio::time::sleep(self.remaining(at_ms)).await;
    }
}

/// A new id made at `ms` (unix ms, read by a [`Clock`]): a UUID v7 of that time, its random part
/// random.
pub fn id_at(ms: u64) -> uuid::Uuid {
    let nanos = u32::try_from((ms % 1_000) * 1_000_000).unwrap_or(0);
    uuid::Uuid::new_v7(uuid::Timestamp::from_unix(
        uuid::NoContext,
        ms / 1_000,
        nanos,
    ))
}

/// Until `at` (tokio's time), the earliest expiry of what is held, or until `told` is notified that
/// what is held changed, whichever comes first.
pub async fn until_or_told(at: Option<tokio::time::Instant>, told: &Notify) {
    match at {
        Some(at) => {
            tokio::select! {
                () = tokio::time::sleep_until(at) => {}
                () = told.notified() => {}
            }
        }
        None => told.notified().await,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/time/mod.rs"]
mod tests;
