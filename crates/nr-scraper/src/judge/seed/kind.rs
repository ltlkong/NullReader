//! The judge's seed as a kind of seed data ([`nr_shared::seed`]).

use std::path::PathBuf;

use nr_shared::seed::{NamedSet, SeedKind};

use super::{Dir, FILES, Seeds, merge};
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
        let dirs: Vec<Dir> = sets
            .iter()
            .map(|set| Dir::of(PathBuf::from(&set.name), &set.docs))
            .collect();
        let read = merge(&dirs)
            .map_err(|e| e.to_string())?
            .ok_or("the sets hold no item: there is nothing to judge by")?;
        Ok(read.seeds)
    }

    fn compile(seeds: Seeds) -> Result<Compiled, String> {
        Compiled::compile(seeds).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/seed/kind.rs"]
mod tests;
