//! The action programs' seed as a kind of seed data ([`SeedKind`]).

use nr_shared::seed::{NamedSet, SeedKind};

use crate::actions::program::{Program, Set};

/// The files a set may hold, in the order they are read.
pub const DOCUMENTS: [&str; 2] = ["consent.yaml", "market.yaml"];

/// The action programs' seed.
#[derive(Debug)]
pub struct ActionSeed;

impl SeedKind for ActionSeed {
    const NAME: &'static str = "actions";
    const DOCUMENTS: &'static [&'static str] = &DOCUMENTS;
    type Merged = Vec<Program>;
    type Held = Set;

    fn merge(sets: &[NamedSet]) -> Result<Vec<Program>, String> {
        let mut programs = Vec::new();
        for set in sets {
            for document in DOCUMENTS {
                programs.extend(set.list::<Program>(document)?);
            }
        }
        Ok(programs)
    }

    fn compile(programs: Vec<Program>) -> Result<Set, String> {
        Set::new(programs)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/actions/seed/kind.rs"]
mod tests;
