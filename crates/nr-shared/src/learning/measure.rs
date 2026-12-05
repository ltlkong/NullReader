//! The shared measure of a route's parts from what was learned of a site.

use super::{Counts, Learned, Row, Rows};
use crate::model::{GroupKey, ScraperKind};

/// A part's chance before anything is known of it.
pub const EVEN_ODDS: f64 = 0.5;
/// How many routes a part's start weighs as.
const STARTING_WEIGHT: f64 = 2.0;

/// Where a part's row is read: a scope of what was learned of a site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// The page's template on the site.
    Template,
    /// The site (its origin).
    Site,
    /// The anti-bot vendor last seen on the site.
    Vendor,
    /// Every site of the country.
    Everywhere,
}

impl Scope {
    /// The rows of `learned` at this scope.
    pub fn rows(self, learned: &Learned) -> &Rows {
        match self {
            Scope::Template => &learned.template,
            Scope::Site => &learned.site,
            Scope::Vendor => &learned.vendor,
            Scope::Everywhere => &learned.everywhere,
        }
    }

    /// The site's own scopes: what it did, not what its like did.
    pub fn here(self) -> bool {
        matches!(self, Scope::Template | Scope::Site)
    }
}

/// Where an exit's or a group's row is read.
pub const EXIT_SCOPES: [Scope; 2] = [Scope::Site, Scope::Vendor];
/// Where a door's row is read.
pub const DOOR_SCOPES: [Scope; 1] = [Scope::Site];

/// A part's own row: its row at the first of `scopes` that judged it, and that scope.
pub fn own(learned: &Learned, row: &Row, scopes: &[Scope]) -> Option<(Counts, Scope)> {
    own_with(learned, row, scopes, &Counts::default())
}

/// A part's own row with `added` counted at the first of `scopes`.
pub fn own_with(
    learned: &Learned,
    row: &Row,
    scopes: &[Scope],
    added: &Counts,
) -> Option<(Counts, Scope)> {
    scopes.iter().enumerate().find_map(|(at, scope)| {
        let mut counts = scope.rows(learned).get(row).copied().unwrap_or_default();
        if at == 0 {
            counts.add_all(added, 1.0);
        }
        counts.judged().then_some((counts, *scope))
    })
}

/// An exit's or a group's own row ([`EXIT_SCOPES`]).
pub fn exit(learned: &Learned, row: &Row) -> Option<Counts> {
    own(learned, row, &EXIT_SCOPES).map(|(counts, _)| counts)
}

/// A seed's door's own row, or its group's ([`DOOR_SCOPES`]).
pub fn door(learned: &Learned, row: &Row) -> Option<Counts> {
    own(learned, row, &DOOR_SCOPES).map(|(counts, _)| counts)
}

/// The chance of a part with `passed` and `refused` that starts at `s`.
pub fn chance(passed: f64, refused: f64, s: f64) -> f64 {
    (STARTING_WEIGHT * s + passed) / (STARTING_WEIGHT + passed + refused)
}

/// The start of a part whose parent passed and refused so.
pub fn start(parent: Option<(f64, f64)>) -> f64 {
    parent.map_or(EVEN_ODDS, |(passed, refused)| {
        chance(passed, refused, EVEN_ODDS)
    })
}

/// Where a new visitor's exit for `kind` through a seed of `group` starts.
pub fn group_start(learned: &Learned, kind: &ScraperKind, group: &GroupKey) -> f64 {
    let of_group = group.named().then(|| group.clone()).and_then(|group| {
        let row = Row::Group {
            scraper: kind.clone(),
            group,
        };
        exit(learned, &row)
    });
    start(of_group.map(|c| (c.passed, c.refused)))
}

/// Where the door of a seed of `group` starts: its group's door row, for a group the operator
/// named.
pub fn door_start(learned: &Learned, group: &GroupKey) -> f64 {
    let of_group = group.named().then(|| group.clone()).and_then(|group| {
        let row = Row::GroupDoor { group };
        door(learned, &row)
    });
    start(of_group.map(|c| (c.passed, c.refused)))
}

/// The usual time to the document of `kind`'s exits on the site.
pub fn typical_document_ms(learned: &Learned, kind: &ScraperKind) -> Option<f64> {
    EXIT_SCOPES.into_iter().find_map(|scope| {
        let (mut documents, mut ms) = (0.0, 0.0);
        for (row, c) in scope.rows(learned) {
            if matches!(row, Row::Exit { scraper: k, .. } if k == kind) {
                documents += c.documents;
                ms += c.document_ms;
            }
        }
        (documents > 0.0).then(|| ms / documents)
    })
}

/// How an exit's time to the document (its own row, `own`) compares with `typical_ms`.
pub fn pace(own: Option<&Counts>, typical_ms: Option<f64>) -> f64 {
    match (own, typical_ms) {
        (Some(c), Some(t)) if c.documents > 0.0 && t > 0.0 => {
            (c.document_ms + t) / (c.documents + 1.0) / t
        }
        _ => 1.0,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/learning/measure.rs"]
mod tests;
