//! The action programs' seed as a kind of seed data ([`SeedKind`]).

use nr_shared::seed::{NamedSet, SeedKind};
use serde::Deserialize;

use crate::actions::pace::Strokes;
use crate::actions::program::{Program, Set};

/// The files of programs a set may hold, in the order they are read.
const PROGRAMS: [&str; 2] = ["consent.yaml", "market.yaml"];

/// The file of the hand's seed, which one set holds.
const HAND: &str = "hand.yaml";

/// The files a set may hold.
pub const DOCUMENTS: [&str; 3] = [PROGRAMS[0], PROGRAMS[1], HAND];

/// The hand's seed (`hand.yaml`).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandSeed {
    /// Its strokes over a page whose check measures it.
    pub strokes: Strokes,
}

/// The sets merged: their programs in order, and the hand's seed of the one set that holds it.
#[derive(Debug, Default)]
pub struct Merged {
    /// The programs, in the sets' order.
    pub programs: Vec<Program>,
    /// The hand's seed.
    pub hand: Option<HandSeed>,
}

/// The action programs' seed.
#[derive(Debug)]
pub struct ActionSeed;

impl SeedKind for ActionSeed {
    const NAME: &'static str = "actions";
    const DOCUMENTS: &'static [&'static str] = &DOCUMENTS;
    type Merged = Merged;
    type Held = Set;

    fn merge(sets: &[NamedSet]) -> Result<Merged, String> {
        let mut merged = Merged::default();
        let mut hand_in: Option<&str> = None;
        for set in sets {
            for document in PROGRAMS {
                merged.programs.extend(set.list::<Program>(document)?);
            }
            if let Some(hand) = set.one::<HandSeed>(HAND)? {
                if let Some(before) = hand_in {
                    return Err(format!("{HAND} is in two seed sets: {before} and {}", set.name));
                }
                hand_in = Some(&set.name);
                merged.hand = Some(hand);
            }
        }
        Ok(merged)
    }

    fn compile(merged: Merged) -> Result<Set, String> {
        let hand = merged.hand.ok_or_else(|| format!("no set holds {HAND}"))?;
        Set::new(merged.programs, hand.strokes)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/actions/seed/kind.rs"]
mod tests;
