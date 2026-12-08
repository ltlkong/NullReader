//! The URL cleaning rules' seed as a kind of seed data ([`SeedKind`]).

use std::collections::HashMap;

use super::super::UrlRules;
use super::super::rules::{self, NamedProvider};
use crate::seed::{NamedSet, SeedKind};

/// The file a set is.
pub(super) const DOCUMENT: &str = "rules.json";

/// The URL cleaning rules' seed.
#[derive(Debug)]
pub struct UrlCleanSeed;

/// The sets' providers merged, in their order, with how many each set gave.
#[derive(Debug)]
pub struct Merged {
    providers: Vec<NamedProvider>,
    /// Each set's name and how many of the providers, in their order, are its.
    sets: Vec<(String, usize)>,
}

impl SeedKind for UrlCleanSeed {
    const NAME: &'static str = "url-clean";
    const DOCUMENTS: &'static [&'static str] = &[DOCUMENT];
    type Merged = Merged;
    type Held = UrlRules;

    fn merge(sets: &[NamedSet]) -> Result<Merged, String> {
        let mut merged = Merged {
            providers: Vec::new(),
            sets: Vec::with_capacity(sets.len()),
        };
        let mut named_in: HashMap<String, &str> = HashMap::new();
        for set in sets {
            let at = |e: String| format!("{}/{DOCUMENT}: {e}", set.name);
            let Some(text) = set.files.get(DOCUMENT) else {
                return Err(format!(
                    "{}: holds no {DOCUMENT}, and a set is that one file of rules",
                    set.name
                ));
            };
            let providers = rules::read(text).map_err(at)?;
            merged.sets.push((set.name.clone(), providers.len()));
            for named in providers {
                if let Some(first) = named_in.get(&named.name) {
                    return Err(at(format!(
                        "provider {:?} is named again: set {first} names it",
                        named.name
                    )));
                }
                named_in.insert(named.name.clone(), &set.name);
                merged.providers.push(named);
            }
        }
        Ok(merged)
    }

    /// The providers compiled once; when they do not, each set compiled alone names the one that
    /// does not.
    fn compile(merged: Merged) -> Result<UrlRules, String> {
        UrlRules::compile(&merged.providers).map_err(|why| {
            let mut from = 0;
            for (name, given) in &merged.sets {
                let theirs = &merged.providers[from..from + given];
                if let Err(e) = UrlRules::compile(theirs) {
                    return format!("{name}/{DOCUMENT}: {e}");
                }
                from += given;
            }
            why
        })
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/site/clean/seed/kind.rs"]
mod tests;
