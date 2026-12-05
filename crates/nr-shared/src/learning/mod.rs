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
        /// The tasks' country, lowercase.
        country: String,
        /// The template's or the origin's site key.
        key: String,
    },
    /// An anti-bot vendor's rows, over every site it guards.
    Vendor(String),
    /// Every site's learned rows in a country.
    Everywhere {
        /// The tasks' country, lowercase.
        country: String,
    },
    /// The vendor last named on an origin (the field `vendor`), kept [`KEPT_DAYS`] after it was.
    VendorOf(String),
}

/// The field of [`Of::VendorOf`] that names the vendor.
pub const VENDOR_FIELD: &str = "vendor";

/// Whether a row is counted at a level.
type CountedHere = fn(&Row) -> bool;

/// Where each of `counted`'s rows is counted, with what it adds there.
pub fn levels(counted: &Counted) -> Vec<(Of, Vec<&(Row, Counts)>)> {
    let country = counted.country.clone().unwrap_or_default();
    // Each level with the rows counted there (`Row::of_kind`, `Row::of_door`).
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
    if let Some(vendor) = &counted.vendor {
        levels.push((Of::Vendor(vendor.clone()), |row| !row.of_door()));
    }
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

/// A level's rows as read and held.
#[derive(Debug, Clone, Default)]
pub struct Level {
    days: HashMap<Row, Vec<(u64, Counts)>>,
    vendor: Option<String>,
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

    /// A field written: a day's counter added to, or the vendor set.
    fn heard(&mut self, field: &str, value: &str) -> Result<(), String> {
        if field == VENDOR_FIELD {
            self.vendor = Some(value.to_string());
            return Ok(());
        }
        let Some((row, day, counter)) = day_field(field) else {
            return Err(format!("field `{field}` is not `<row> <day> <counter>`"));
        };
        let Ok(by) = value.parse::<f64>() else {
            return Err(format!("field `{field}` holds `{value}`, not a count"));
        };
        let days = self.days.entry(row).or_default();
        let at = if let Some(at) = days.iter().position(|(d, _)| *d == day) {
            at
        } else {
            days.push((day, Counts::default()));
            days.len() - 1
        };
        days[at].1.add(counter, by);
        Ok(())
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
    let counter = Counter::parse(words.next()?)?;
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
