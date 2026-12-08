//! The judge's seed as a kind of seed data ([`nr_shared::seed`]).

use nr_shared::seed::{NamedSet, SeedKind};

use super::{FILES, Seeds, merge};
use crate::judge::compile::Compiled;

/// The judge's seed.
#[derive(Debug)]
pub struct JudgeSeed;

impl SeedKind for JudgeSeed {
    const NAME: &'static str = "judge";
    const DOCUMENTS: &'static [&'static str] = &FILES;
    type Merged = Seeds;
    type Held = Compiled;

    fn merge(sets: &[NamedSet]) -> Result<Seeds, String> {
        merge(sets)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "the sets hold no item: there is nothing to judge by".into())
    }

    fn compile(seeds: Seeds) -> Result<Compiled, String> {
        Compiled::compile(seeds).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/seed/kind.rs"]
mod tests;
