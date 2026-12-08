//! The programs of seed directories, in their order, checked: what a test acts by.

use std::path::Path;

use nr_scraper::actions::Set;
use nr_scraper::actions::seed::ActionSeed;
use nr_shared::seed::files::read_dir;
use nr_shared::seed::{NamedSet, SeedKind};

/// The programs of `dirs`, merged in their order into one checked set.
///
/// # Errors
/// A message saying why when a directory cannot be read, or its documents do not merge or check as
/// the action programs' seed.
pub fn read_dirs(dirs: &[&Path]) -> Result<Set, String> {
    let sets = dirs
        .iter()
        .map(|dir| {
            Ok(NamedSet {
                name: dir.display().to_string(),
                files: read_dir(dir)?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    ActionSeed::compile(ActionSeed::merge(&sets)?)
}
