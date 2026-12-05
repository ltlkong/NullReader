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

impl SeedKind for UrlCleanSeed {
    const NAME: &'static str = "url-clean";
    const DOCUMENTS: &'static [&'static str] = &[DOCUMENT];
    type Merged = Vec<NamedProvider>;
    type Held = UrlRules;

    fn merge(sets: &[NamedSet]) -> Result<Vec<NamedProvider>, String> {
        let mut merged: Vec<NamedProvider> = Vec::new();
        let mut named_in: HashMap<String, &str> = HashMap::new();
        for set in sets {
            let at = |e: String| format!("{}/{DOCUMENT}: {e}", set.name);
            let Some(text) = set.docs.get(DOCUMENT) else {
                return Err(format!(
                    "{}: holds no {DOCUMENT}, and a set is that one file of rules",
                    set.name
                ));
            };
            let providers = rules::read(text).map_err(at)?;
            UrlRules::compile(&providers).map_err(at)?;
            for named in providers {
                if let Some(first) = named_in.get(&named.name) {
                    return Err(at(format!(
                        "provider {:?} is named again: set {first} names it",
                        named.name
                    )));
                }
                named_in.insert(named.name.clone(), &set.name);
                merged.push(named);
            }
        }
        UrlRules::compile(&merged)?;
        Ok(merged)
    }

    fn compile(merged: Vec<NamedProvider>) -> Result<UrlRules, String> {
        UrlRules::compile(&merged)
    }
}

#[cfg(test)]
#[path = "../../../../tests/unit/site/clean/seed/kind.rs"]
mod tests;
