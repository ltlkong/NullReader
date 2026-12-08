//! The sets merged into one (see the module above).

use std::collections::{HashMap, HashSet};

use nr_shared::model::CheckId;
use nr_shared::seed::{self, NamedSet};
use serde::de::DeserializeOwned;

use super::{
    ActivityRules, Check, InterceptionSeed, List, NamedCondition, ProbeParams, Rule, Seeds, Vendor,
};
use crate::judge::compile::{SeedError, check_rule};

/// The files a seed directory may hold, in the order they are read.
pub const FILES: [&str; 8] = [
    "rules.yaml",
    "conditions.yaml",
    "lists.yaml",
    "vendors.yaml",
    "checks.yaml",
    "interception.yaml",
    "activity.yaml",
    "probe.yaml",
];

/// Merge `sets`, in their order, each file read in the order of [`FILES`]. What compiles is
/// checked when the merged set is compiled ([`crate::judge::Compiled::compile`]), once.
///
/// # Errors
/// [`SeedError`], naming the file and the item where there is one, when a file does not parse, a
/// rule does not check, an id is written twice among the items of its kind, `activity.yaml`,
/// `probe.yaml` or `interception.yaml`'s `sister_brand_characters` is in two sets, or a rule names
/// a vendor or a check declared in no set up to its own. `None` when the sets hold no item.
pub(super) fn merge(sets: &[NamedSet]) -> Result<Option<Seeds>, SeedError> {
    let mut seeds = Seeds::default();
    let mut seen = Seen::default();
    let mut items = 0;
    for set in sets {
        let mut rules = Vec::new();
        for name in FILES {
            let Some(text) = set.files.get(name) else {
                continue;
            };
            let path = &format!("{}/{name}", set.name);
            match name {
                "rules.yaml" => {
                    for (n, rule) in list::<Rule>(path, text)?.into_iter().enumerate() {
                        let at = Item::new(path, n, &rule.id);
                        check_rule(&rule).map_err(|p| at.error(&p))?;
                        seen.id("rule", &rule.id, &at)?;
                        rules.push((at, rule));
                    }
                }
                "conditions.yaml" => {
                    for (n, item) in list::<NamedCondition>(path, text)?.into_iter().enumerate() {
                        seen.id("condition", &item.id, &Item::new(path, n, &item.id))?;
                        seeds.conditions.push(item);
                    }
                }
                "lists.yaml" => {
                    for (n, item) in list::<List>(path, text)?.into_iter().enumerate() {
                        seen.id("list", &item.id, &Item::new(path, n, &item.id))?;
                        seeds.lists.push(item);
                    }
                }
                "vendors.yaml" => {
                    for (n, item) in list::<Vendor>(path, text)?.into_iter().enumerate() {
                        seen.id("vendor", &item.id, &Item::new(path, n, &item.id))?;
                        seen.vendors.insert(item.id.clone());
                        seeds.vendors.push(item);
                    }
                }
                "checks.yaml" => {
                    for (n, item) in list::<Check>(path, text)?.into_iter().enumerate() {
                        let id = item.id.to_string();
                        seen.id("check", &id, &Item::new(path, n, &id))?;
                        seen.checks.insert(item.id.clone());
                        seeds.checks.push(item);
                    }
                }
                "interception.yaml" => {
                    let Some(map) = one::<InterceptionSeed>(path, text)? else {
                        continue;
                    };
                    if let Some(least) = map.sister_brand_characters {
                        seen.once("interception.yaml's sister_brand_characters", path)?;
                        seeds.interception.sister_brand_characters = Some(least);
                        items += 1;
                    }
                    for (n, item) in map.block.into_iter().enumerate() {
                        seen.id("interception item", &item.id, &Item::new(path, n, &item.id))?;
                        seeds.interception.block.push(item);
                    }
                    for (n, item) in map.shared_hosting.into_iter().enumerate() {
                        seen.id(
                            "shared hosting domain",
                            &item.domain,
                            &Item::new(path, n, &item.domain),
                        )?;
                        seeds.interception.shared_hosting.push(item);
                    }
                }
                "activity.yaml" => {
                    if let Some(map) = one::<ActivityRules>(path, text)? {
                        seen.once("activity.yaml", path)?;
                        seeds.activity = Some(map);
                        items += 1;
                    }
                }
                "probe.yaml" => {
                    if let Some(map) = one::<ProbeParams>(path, text)? {
                        seen.once("probe.yaml", path)?;
                        seeds.probe = Some(map);
                        items += 1;
                    }
                }
                other => unreachable!("no seed file {other}"),
            }
        }
        // What the directory's rules name is declared there or before.
        for (at, rule) in rules {
            if let Some(vendor) = &rule.vendor
                && !seen.vendors.contains(vendor)
            {
                return Err(at.error(&format!(
                    "vendor `{vendor}` is declared in no vendors.yaml of this set or one before"
                )));
            }
            if let Some(check) = &rule.check
                && !seen.checks.contains(check)
            {
                return Err(at.error(&format!(
                    "check `{check}` is declared in no checks.yaml of this set or one before"
                )));
            }
            seeds.rules.push(rule);
        }
    }
    items += seeds.conditions.len();
    items += seeds.rules.len() + seeds.lists.len() + seeds.vendors.len() + seeds.checks.len();
    items += seeds.interception.block.len() + seeds.interception.shared_hosting.len();
    if items == 0 {
        return Ok(None);
    }
    Ok(Some(seeds))
}

/// Where an item is written: its file, its place there and its id.
struct Item {
    at: String,
}

impl Item {
    fn new(path: &str, n: usize, id: &str) -> Self {
        Self {
            at: format!("{path}: item {} (id {id:?})", n + 1),
        }
    }

    fn error(&self, problem: &str) -> SeedError {
        SeedError(format!("{}: {problem}", self.at))
    }
}

/// The ids taken so far, per kind, with where; the names declared so far.
#[derive(Default)]
struct Seen {
    ids: HashMap<(&'static str, String), String>,
    once: HashMap<&'static str, String>,
    vendors: HashSet<String>,
    checks: HashSet<CheckId>,
}

impl Seen {
    fn id(&mut self, kind: &'static str, id: &str, at: &Item) -> Result<(), SeedError> {
        match self.ids.insert((kind, id.to_string()), at.at.clone()) {
            None => Ok(()),
            Some(before) => Err(SeedError(format!(
                "{kind} {id:?} is written twice: {before}, and {}",
                at.at
            ))),
        }
    }

    fn once(&mut self, file: &'static str, path: &str) -> Result<(), SeedError> {
        let here = path.to_string();
        match self.once.insert(file, here.clone()) {
            None => Ok(()),
            Some(before) => Err(SeedError(format!(
                "{file} is in two seed sets: {before} and {here}"
            ))),
        }
    }
}

fn list<T: DeserializeOwned>(path: &str, text: &str) -> Result<Vec<T>, SeedError> {
    Ok(one::<Vec<T>>(path, text)?.unwrap_or_default())
}

fn one<T: DeserializeOwned>(path: &str, text: &str) -> Result<Option<T>, SeedError> {
    seed::read(path, text).map_err(SeedError)
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/seed/load.rs"]
mod tests;
