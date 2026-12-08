//! The judge's seed: what the seed directories' files say, merged into one set, a kind of seed data
//! (`kind`, loaded, uploaded and followed by [`nr_shared::seed`]; its sets are
//! `worker.seeds.judge`); and the block lists the worker downloads, the judge's fetched kind
//! (`block_lists`).

pub(crate) mod block_lists;
mod kind;
mod load;
mod rule;
mod schema;

use serde::{Deserialize, Serialize};

pub use self::kind::JudgeSeed;
pub use self::load::FILES;
use self::load::merge;
pub use self::rule::{
    Condition, CookieTest, DocumentKind, FactTest, HeaderTest, ListRef, Literal, Of, Pattern, Rule,
    Selection, UrlTest,
};
pub use self::schema::{
    ActivityRules, Check, Heartbeat, Intercept, InterceptionSeed, List, Loaders, NamedCondition,
    Passes, Prefetch, ProbeParams, ReadyRules, SharedHosting, Statuses, Vendor, VendorHost,
};

/// Every seed directory's items, merged: the set the worker stores and scrapers compile.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Seeds {
    /// The rules (`rules.yaml`), in the order the directories write them.
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// The conditions several rules read (`conditions.yaml`).
    #[serde(default)]
    pub conditions: Vec<NamedCondition>,
    /// The lists a part of the judge reads by id (`lists.yaml`).
    #[serde(default)]
    pub lists: Vec<List>,
    /// The vendors a rule may name (`vendors.yaml`).
    #[serde(default)]
    pub vendors: Vec<Vendor>,
    /// The kinds of check a challenge is (`checks.yaml`).
    #[serde(default)]
    pub checks: Vec<Check>,
    /// What a page is kept from sending (`interception.yaml`).
    #[serde(default)]
    pub interception: InterceptionSeed,
    /// Which of a live page's requests are its activity (`activity.yaml`), from the one directory
    /// that holds it.
    #[serde(default)]
    pub activity: Option<ActivityRules>,
    /// The in-page probe's parameters (`probe.yaml`), from the one directory that holds it.
    #[serde(default)]
    pub probe: Option<ProbeParams>,
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/seed/mod.rs"]
mod tests;
