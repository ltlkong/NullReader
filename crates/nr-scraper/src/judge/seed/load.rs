//! The seed directories read and merged into one set (see the module above).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use nr_shared::model::CheckId;
use nr_shared::seed::{self, Docs};
use serde::de::DeserializeOwned;

use super::{
    ActivityRules, Check, InterceptionSeed, List, NamedCondition, ProbeParams, Rule, Seeds, Vendor,
};
use crate::judge::compile::{Compiled, SeedError, check_rule};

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

/// One directory's files as read: its path as told, and each file there by name with its text.
#[derive(Debug, Clone)]
pub struct Dir {
    /// The directory's path as told, which errors name.
    pub path: PathBuf,
    /// Each seed file there, by name with its text, in the order they are read.
    pub files: Vec<(&'static str, String)>,
}

/// The directories' set.
#[derive(Debug, Clone)]
pub struct Read {
    /// Every directory's items, merged.
    pub seeds: Seeds,
}

impl Dir {
    /// The seed files of `docs`, in the order they are read, as the directory `path`.
    pub fn of(path: PathBuf, docs: &Docs) -> Self {
        let files = FILES
            .into_iter()
            .filter_map(|name| docs.get(name).map(|text| (name, text.clone())))
            .collect();
        Self { path, files }
    }
}

/// Merge directories already read ([`Dir::of`]).
///
/// # Errors
/// [`SeedError`], naming the file and the item where there is one, when a file does not parse, a
/// rule does not check, an id is written twice among the items of its kind, `activity.yaml` or
/// `probe.yaml` is in two directories, a rule names a vendor or a check declared in no directory up
/// to its own, or the merged set does not compile.
pub fn merge(dirs: &[Dir]) -> Result<Option<Read>, SeedError> {
    let mut seeds = Seeds::default();
    let mut seen = Seen::default();
    let mut items = 0;
    for dir in dirs {
        let mut rules = Vec::new();
        for (name, text) in &dir.files {
            let path = dir.path.join(name);
            match *name {
                "rules.yaml" => {
                    for (n, rule) in list::<Rule>(&path, text)?.into_iter().enumerate() {
                        let at = Item::new(&path, n, &rule.id);
                        check_rule(&rule).map_err(|p| at.error(&p))?;
                        seen.id("rule", &rule.id, &at)?;
                        rules.push((at, rule));
                    }
                }
                "conditions.yaml" => {
                    for (n, item) in list::<NamedCondition>(&path, text)?.into_iter().enumerate() {
                        seen.id("condition", &item.id, &Item::new(&path, n, &item.id))?;
                        seeds.conditions.push(item);
                    }
                }
                "lists.yaml" => {
                    for (n, item) in list::<List>(&path, text)?.into_iter().enumerate() {
                        seen.id("list", &item.id, &Item::new(&path, n, &item.id))?;
                        seeds.lists.push(item);
                    }
                }
                "vendors.yaml" => {
                    for (n, item) in list::<Vendor>(&path, text)?.into_iter().enumerate() {
                        seen.id("vendor", &item.id, &Item::new(&path, n, &item.id))?;
                        seen.vendors.insert(item.id.clone());
                        seeds.vendors.push(item);
                    }
                }
                "checks.yaml" => {
                    for (n, item) in list::<Check>(&path, text)?.into_iter().enumerate() {
                        let id = item.id.to_string();
                        seen.id("check", &id, &Item::new(&path, n, &id))?;
                        seen.checks.insert(item.id.clone());
                        seeds.checks.push(item);
                    }
                }
                "interception.yaml" => {
                    let Some(map) = one::<InterceptionSeed>(&path, text)? else {
                        continue;
                    };
                    for (n, item) in map.block.into_iter().enumerate() {
                        seen.id(
                            "interception item",
                            &item.id,
                            &Item::new(&path, n, &item.id),
                        )?;
                        seeds.interception.block.push(item);
                    }
                }
                "activity.yaml" => {
                    if let Some(map) = one::<ActivityRules>(&path, text)? {
                        seen.once("activity.yaml", &path)?;
                        seeds.activity = Some(map);
                        items += 1;
                    }
                }
                "probe.yaml" => {
                    if let Some(map) = one::<ProbeParams>(&path, text)? {
                        seen.once("probe.yaml", &path)?;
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
                    "vendor `{vendor}` is declared in no vendors.yaml of this directory or one before"
                )));
            }
            if let Some(check) = &rule.check
                && !seen.checks.contains(check)
            {
                return Err(at.error(&format!(
                    "check `{check}` is declared in no checks.yaml of this directory or one before"
                )));
            }
            seeds.rules.push(rule);
        }
    }
    items += seeds.conditions.len();
    items += seeds.rules.len() + seeds.lists.len() + seeds.vendors.len() + seeds.checks.len();
    items += seeds.interception.block.len();
    if items == 0 {
        return Ok(None);
    }
    Compiled::compile(seeds.clone())?;
    Ok(Some(Read { seeds }))
}

/// Where an item is written: its file, its place there and its id.
struct Item {
    at: String,
}

impl Item {
    fn new(path: &Path, n: usize, id: &str) -> Self {
        Self {
            at: format!("{}: item {} (id {id:?})", path.display(), n + 1),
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

    fn once(&mut self, file: &'static str, path: &Path) -> Result<(), SeedError> {
        let here = path.display().to_string();
        match self.once.insert(file, here.clone()) {
            None => Ok(()),
            Some(before) => Err(SeedError(format!(
                "{file} is in two seed directories: {before} and {here}"
            ))),
        }
    }
}

fn list<T: DeserializeOwned>(path: &Path, text: &str) -> Result<Vec<T>, SeedError> {
    Ok(one::<Vec<T>>(path, text)?.unwrap_or_default())
}

fn one<T: DeserializeOwned>(path: &Path, text: &str) -> Result<Option<T>, SeedError> {
    seed::read(&path.display().to_string(), text).map_err(SeedError)
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/seed/load.rs"]
mod tests;
