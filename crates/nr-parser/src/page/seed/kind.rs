//! The parsers' seed as a kind of seed data ([`SeedKind`]).

use nr_shared::seed::{NamedSet, SeedKind};

use super::PartsSeed;
use crate::page::parts::PageParts;

/// The page parts' document.
pub(super) const PARTS: &str = "parts.yaml";

/// The parsers' seed.
#[derive(Debug)]
pub struct ParserSeed;

/// The page parts as written in the one set that holds them, read and not yet checked
/// ([`ParserSeed::merge`] to [`ParserSeed::compile`]).
#[derive(Debug)]
pub struct PartsWritten(PartsSeed);

impl SeedKind for ParserSeed {
    const NAME: &'static str = "parser";
    const DOCUMENTS: &'static [&'static str] = &[PARTS];
    /// The page parts as written, in the one set that holds them.
    type Merged = PartsWritten;
    type Held = PageParts;

    /// The one set that holds `parts.yaml`: refused, saying why, when none or two do.
    fn merge(sets: &[NamedSet]) -> Result<PartsWritten, String> {
        let mut written = sets.iter().filter(|set| set.docs.contains_key(PARTS));
        let Some(set) = written.next() else {
            return Err(format!("no {PARTS}"));
        };
        if let Some(other) = written.next() {
            return Err(format!(
                "{PARTS} is in two sets: {} and {}",
                set.name, other.name
            ));
        }
        set.one(PARTS)?
            .map(PartsWritten)
            .ok_or_else(|| format!("{}/{PARTS}: is empty", set.name))
    }

    /// The page parts, read and checked: refused, saying why, when they do not read or check.
    fn compile(PartsWritten(seed): PartsWritten) -> Result<PageParts, String> {
        PageParts::compile(seed)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/page/seed/kind.rs"]
mod tests;
