//! Identical requests follow one task.

use serde::Serialize;
use xxhash_rust::xxh3::xxh3_128;

use crate::model::{Action, Format, Selectors, TaskSpec, TaskTypeSpec};

/// What makes two scrapes the same request, as their key hashes it.
#[derive(Serialize)]
struct Same<'a> {
    url: &'a str,
    country: &'a str,
    formats: Vec<&'a Format>,
    actions: &'a [Action],
    selectors: &'a Selectors,
}

/// The key of scrape `spec`'s request.
pub fn follow_key(spec: &TaskSpec) -> Option<String> {
    if !matches!(spec.type_spec, TaskTypeSpec::Scrape) {
        return None;
    }
    let mut formats: Vec<&Format> = spec.formats.iter().collect();
    formats.sort_unstable();
    formats.dedup();
    let same = Same {
        url: &spec.url,
        country: &spec.country,
        formats,
        actions: &spec.actions,
        selectors: &spec.selectors,
    };
    let json = serde_json::to_vec(&same).expect("a request's own fields serialize");
    Some(format!("{:032x}", xxh3_128(&json)))
}

#[cfg(test)]
#[path = "../../tests/unit/tasks/follow.rs"]
mod tests;
