//! What the system has learned about sites: counts by day.

mod counted;
mod held;
pub mod measure;
#[cfg(test)]
#[path = "../../tests/support/learning/memory.rs"]
mod memory;
mod rows;
mod store;

use std::collections::HashMap;

pub use counted::{Counted, Said, Saying, counted, said};
pub use held::HeldLearning;
#[cfg(test)]
pub use memory::MemoryLearningStore;
pub use rows::{Counter, Counts, Learned, Row, Rows, State};
pub use store::{Changed, LearningStore};

use crate::held::Weigh;
use crate::model::Country;

/// A day's counts are kept this many days.
pub const KEPT_DAYS: u64 = 7;

/// What a count of `day` weighs on `today` (both [`day_of`](crate::time::day_of), the day a count
/// made at a time belongs to).
pub fn weight(day: u64, today: u64) -> Option<f64> {
    let age = today.saturating_sub(day);
    (age < KEPT_DAYS).then(|| 0.5f64.powi(age as i32))
}

/// Where learned rows are kept.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Of {
    /// A template's or an origin's (a site key's) rows in a country.
    Site {
        /// The tasks' country as rows are keyed by it ([`Country::key`]); empty when not known.
        country: String,
        /// The template's or the origin's site key.
        key: String,
    },
    /// An anti-bot vendor's rows, over every site it guards.
    Vendor(String),
    /// Every site's learned rows in a country.
    Everywhere {
        /// The tasks' country as rows are keyed by it ([`Country::key`]); empty when not known.
        country: String,
    },
    /// The vendor last named on an origin (the field `vendor`), kept [`KEPT_DAYS`] after it was.
    VendorOf(String),
}

/// The field of [`Of::VendorOf`] that names the vendor.
pub const VENDOR_FIELD: &str = "vendor";

/// Whether a row is counted at a level.
type CountedHere = fn(&Row) -> bool;

/// Where each of `counted`'s rows is counted, with what it adds there: its template's and its
/// origin's site keys, and everywhere. What is counted at its site's vendor is [`at_vendor`]'s.
pub fn levels(counted: &Counted) -> Vec<(Of, Vec<&(Row, Counts)>)> {
    let country = counted.country.map_or_else(String::new, Country::key);
    // Each level with the rows counted there (`Row::of_kind`).
    let mut levels: Vec<(Of, CountedHere)> = Vec::new();
    if let Some(template) = &counted.site.template {
        levels.push((
            Of::Site {
                country: country.clone(),
                key: template.clone(),
            },
            Row::of_kind,
        ));
    }
    levels.push((
        Of::Site {
            country: country.clone(),
            key: counted.site.origin.clone(),
        },
        |_| true,
    ));
    levels.push((Of::Everywhere { country }, Row::of_kind));
    levels
        .into_iter()
        .map(|(of, counted_here)| {
            let rows: Vec<_> = counted
                .rows
                .iter()
                .filter(|(row, _)| counted_here(row))
                .collect();
            (of, rows)
        })
        .filter(|(_, rows)| !rows.is_empty())
        .collect()
}

/// What of `counted` is counted at its site's vendor: every row but a door's. The site's vendor is
/// the one its page named, else the one last named on its origin ([`Of::VendorOf`], kept
/// [`KEPT_DAYS`]), which the store reads as it counts; with none known, nothing is counted at a
/// vendor (2026-12-08: a page that passes names no vendor, so a vendor's rows, counted at the
/// vendor a step's own page named, had counted no passes).
pub fn at_vendor(counted: &Counted) -> Vec<&(Row, Counts)> {
    counted
        .rows
        .iter()
        .filter(|(row, _)| !row.of_door())
        .collect()
}

/// A level's rows as read and held.
#[derive(Debug, Clone, Default)]
pub struct Level {
    days: HashMap<Row, Vec<(u64, Counts)>>,
    vendor: Option<String>,
    /// The newest day counted: the days no longer kept on it are dropped, as the store drops them.
    newest: u64,
}

impl Level {
    /// From its fields as stored (field -> value).
    ///
    /// # Errors
    /// A message naming the first field that does not decode.
    pub fn read(raw: HashMap<String, String>) -> Result<Self, String> {
        let mut level = Level::default();
        for (field, value) in raw {
            level.heard(&field, &value)?;
        }
        Ok(level)
    }

    /// A field written: a day's counter set to its total, or the vendor set. A field carries its
    /// whole value, so hearing one twice changes nothing. A day newer than any counted drops the
    /// days it leaves past [`KEPT_DAYS`]; a count of such a day is not kept.
    fn heard(&mut self, field: &str, value: &str) -> Result<(), String> {
        if field == VENDOR_FIELD {
            self.vendor = Some(value.to_string());
            return Ok(());
        }
        let Some((row, day, counter)) = day_field(field) else {
            return Err(format!("field `{field}` is not `<row> <day> <counter>`"));
        };
        let Ok(total) = value.parse::<f64>() else {
            return Err(format!("field `{field}` holds `{value}`, not a count"));
        };
        if day > self.newest {
            self.newest = day;
            self.forget_before(day);
        }
        if weight(day, self.newest).is_none() {
            return Ok(());
        }
        let days = self.days.entry(row).or_default();
        let at = if let Some(at) = days.iter().position(|(d, _)| *d == day) {
            at
        } else {
            days.push((day, Counts::default()));
            days.len() - 1
        };
        days[at].1.set(counter, total);
        Ok(())
    }

    /// Drop the days no longer kept on `today` ([`KEPT_DAYS`]), and the rows left with none.
    fn forget_before(&mut self, today: u64) {
        self.days.retain(|_, days| {
            days.retain(|(day, _)| weight(*day, today).is_some());
            !days.is_empty()
        });
    }

    /// Each row's counts on `today`, each day weighed by its age ([`weight`]).
    fn weighed(&self, today: u64) -> Rows {
        self.days
            .iter()
            .filter_map(|(row, days)| {
                let mut counts = Counts::default();
                let mut any = false;
                for (day, day_counts) in days {
                    if let Some(weight) = weight(*day, today) {
                        counts.add_all(day_counts, weight);
                        any = true;
                    }
                }
                any.then(|| (row.clone(), counts))
            })
            .collect()
    }
}

/// A field `<row> <day> <counter>`.
fn day_field(field: &str) -> Option<(Row, u64, Counter)> {
    let mut words = field.rsplitn(3, ' ');
    let counter = words.next()?.parse().ok()?;
    let day = words.next()?.parse().ok()?;
    let row = Row::parse(words.next()?)?;
    Some((row, day, counter))
}

impl Weigh for Of {
    fn heap(&self) -> usize {
        match self {
            Of::Site { country, key } => country.heap() + key.heap(),
            Of::Vendor(s) | Of::VendorOf(s) => s.heap(),
            Of::Everywhere { country } => country.heap(),
        }
    }
}

impl Weigh for Row {
    fn heap(&self) -> usize {
        match self {
            Row::Kind { scraper: kind, .. } => kind.heap(),
            Row::Exit {
                scraper: kind,
                seed,
                ..
            } => kind.heap() + seed.heap(),
            Row::Group {
                scraper: kind,
                group,
            } => kind.heap() + group.heap(),
            Row::Door { seed } => seed.heap(),
            Row::GroupDoor { group } => group.heap(),
        }
    }
}

impl Weigh for Counts {
    fn heap(&self) -> usize {
        0
    }
}

impl Weigh for Level {
    fn heap(&self) -> usize {
        self.days.heap() + self.vendor.heap()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/learning/mod.rs"]
mod tests;
