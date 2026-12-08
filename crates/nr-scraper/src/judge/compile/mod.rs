//! A seed set checked and compiled: what scrapers judge by.

mod lists;
mod rules;
mod streamed;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(crate) use self::lists::{DECLARED_LOADERS, DRAWN_CONTENT, HIDING_MARKUP, Lists};
pub(crate) use self::rules::{Checks, Op, PATTERN_SIZE_LIMIT, Ready, RuleSet, Test};
pub use self::rules::{RuleError, check_rule};
pub(crate) use self::streamed::{Found, Streamed};
use crate::judge::page::{Conditions, PageSet, condition_text};
use crate::judge::requests::{InterceptSeed, Vendors};
use crate::judge::seed::{ActivityRules, Pattern, ProbeParams, ReadyRules, Seeds};
use crate::judge::tree::{Packages, packages};

/// Why a seed set does not compile.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{0}")]
pub struct SeedError(pub String);

impl From<RuleError> for SeedError {
    fn from(e: RuleError) -> Self {
        Self(e.to_string())
    }
}

/// A checked, compiled seed set.
#[derive(Debug)]
pub struct Compiled {
    rules: RuleSet,
    /// What reading a parsed document takes (the tree layer).
    pages: PageSet,
    pub(crate) lists: Arc<Lists>,
    /// What the streaming pass looks for in each element.
    pub(crate) streamed: Arc<Streamed>,
    pub(crate) activity: Arc<ActivityRules>,
    /// What tells an anti-bot vendor's requests and scripts.
    pub(crate) vendors: Arc<Vendors>,
    /// The kinds of check and the vendors the set declares.
    declared: Declared,
    /// The interception's own rules and the lists it names.
    pub(crate) intercept: InterceptSeed,
    probe: Arc<Probe>,
}

/// The kinds of check (`checks.yaml`) and the vendors (`vendors.yaml`) a set declares.
#[derive(Debug, Default)]
struct Declared {
    checks: HashSet<String>,
    vendors: HashSet<String>,
    /// By vendor, then by kind of check: the element the check is in.
    drawn: HashMap<String, HashMap<String, String>>,
}

/// What the engines' in-page probe is called with.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Probe {
    /// Its parameters (`probe.yaml`).
    #[serde(flatten)]
    pub params: ProbeParams,
    /// What frames a page's content, its text no content (`page-frame`, a CSS selector).
    pub frame: String,
    /// A loader by its markup (`declared-loaders`, a CSS selector).
    pub declared_loaders: String,
}

impl Compiled {
    /// `seeds` checked and compiled, the tree layer working by its own packages.
    ///
    /// # Errors
    /// [`SeedError`] as [`Compiled::compile_with`] returns it.
    pub fn compile(seeds: Seeds) -> Result<Self, SeedError> {
        Self::compile_with(seeds, packages())
    }

    /// [`Compiled::compile`], the tree layer working by `packages`.
    ///
    /// # Errors
    /// [`SeedError`], saying where and why, when the set does not check.
    pub fn compile_with(seeds: Seeds, packages: Packages) -> Result<Self, SeedError> {
        let Seeds {
            rules,
            conditions,
            lists,
            vendors,
            checks,
            interception,
            activity,
            probe,
        } = seeds;
        let told = Vendors::compile(&vendors).map_err(SeedError)?;
        let checks: Checks = checks.into_iter().map(|c| (c.id.clone(), c)).collect();
        for vendor in &vendors {
            for (check, selector) in &vendor.checks {
                let at = || format!("vendors.yaml: `{}` draws `{check}`", vendor.id);
                if !checks.contains_key(check) {
                    return Err(SeedError(format!("{}: no such kind of check", at())));
                }
                packages
                    .css
                    .compile(selector)
                    .map_err(|p| SeedError(format!("{} in {selector:?}: {p}", at())))?;
            }
        }
        let declared = Declared {
            checks: checks.keys().map(|c| c.as_str().to_string()).collect(),
            drawn: vendors
                .iter()
                .filter(|v| !v.checks.is_empty())
                .map(|v| {
                    let drawn = v
                        .checks
                        .iter()
                        .map(|(c, s)| (c.as_str().to_string(), s.clone()));
                    (v.id.clone(), drawn.collect())
                })
                .collect(),
            vendors: vendors.into_iter().map(|v| v.id).collect(),
        };
        let lists = Lists::compile(&lists).map_err(SeedError)?;
        let intercept =
            InterceptSeed::compile(&interception, packages.css.as_ref()).map_err(SeedError)?;
        let activity = activity.ok_or_else(|| SeedError("no activity.yaml".into()))?;
        check_activity(&activity).map_err(|p| SeedError(format!("activity.yaml: {p}")))?;
        let mut named = Conditions::new();
        for condition in conditions {
            let id = condition.id;
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            {
                return Err(SeedError(format!(
                    "condition `{id}`: an id is of a-z, 0-9 and `-`"
                )));
            }
            named.insert(id, condition.xpath);
        }
        let mut probe = probe.ok_or_else(|| SeedError("no probe.yaml".into()))?;
        probe.loaders.named = loader_names(&probe.loaders.named, &named)
            .map_err(|p| SeedError(format!("probe.yaml: loaders.named: {p}")))?;
        let mut pages = PageSet::new(
            packages,
            lists
                .selector_lists()
                .map(|(id, css)| (id.to_string(), css.to_string()))
                .collect(),
            &probe,
        )
        .map_err(SeedError)?;
        // The rules' selector lists are selectors, whether a rule reads them or not.
        for (id, css) in &lists.rules_lists {
            pages
                .selector(css)
                .map_err(|p| SeedError(format!("list `{id}`: {p}")))?;
        }
        // The probe reads the page's frame and its loaders as the lists write them.
        let probe = Probe {
            params: probe,
            frame: lists.page_frame_css.clone(),
            declared_loaders: lists.declared_loaders.clone(),
        };
        for (id, xpath) in &named {
            pages
                .expression(xpath, &named)
                .map_err(|p| SeedError(format!("condition `{id}`: {p}")))?;
        }
        let rules = RuleSet::compile(rules, &checks, &mut pages, &named)?;
        let streamed = Streamed::compile(&lists, &rules).map_err(SeedError)?;
        Ok(Self {
            rules,
            pages,
            lists: Arc::new(lists),
            streamed: Arc::new(streamed),
            activity: Arc::new(activity),
            vendors: Arc::new(told),
            declared,
            intercept,
            probe: Arc::new(probe),
        })
    }

    /// Where `vendor`'s pages draw the kind of check `check` (a CSS selector), when `vendors.yaml`
    /// says.
    pub(crate) fn drawn_in(&self, vendor: &str, check: &str) -> Option<&str> {
        self.declared
            .drawn
            .get(vendor)?
            .get(check)
            .map(String::as_str)
    }

    pub(crate) fn rules(&self) -> &RuleSet {
        &self.rules
    }

    pub(crate) fn pages(&self) -> &PageSet {
        &self.pages
    }

    /// How many rules it has.
    pub fn len(&self) -> usize {
        self.rules.len()
    }

    /// Whether it has no rule.
    pub fn is_empty(&self) -> bool {
        self.rules.len() == 0
    }

    /// Whether the set declares the kind of check `id` (`checks.yaml`).
    pub fn declares_check(&self, id: &str) -> bool {
        self.declared.checks.contains(id)
    }

    /// Whether the set declares the vendor `id` (`vendors.yaml`).
    pub fn declares_vendor(&self, id: &str) -> bool {
        self.declared.vendors.contains(id)
    }

    /// What the in-page probe is called with (`probe.yaml`, and the page's frame from
    /// `lists.yaml`).
    pub fn probe(&self) -> Arc<Probe> {
        self.probe.clone()
    }

    /// Which of a live page's requests are its activity (`activity.yaml`), for the engine that
    /// counts them.
    pub fn activity(&self) -> Arc<ActivityRules> {
        self.activity.clone()
    }

    /// The bounds of when a live page is ready (`crate::judge::ready`).
    pub fn ready(&self) -> &ReadyRules {
        &self.activity.ready
    }

    /// Whether a rule of own requests reads the start of a reply's body: the engine keeps it, else
    /// not.
    pub fn reads_own_bodies(&self) -> bool {
        self.rules.own().reads_body
    }
}

/// A loader's names as the probe and `loaders()` read them, in any case: a JavaScript pattern as
/// written, or the pattern of conditions.yaml it names (`$<id>`), which a rule's `named` sign reads
/// too, its leading `(?i)` the any case they read it in.
fn loader_names(named: &str, conditions: &Conditions) -> Result<String, String> {
    let id = match Pattern::from(named.to_string()) {
        Pattern::Written(written) => return Ok(written),
        Pattern::Condition(id) => id,
    };
    let text = match conditions.get(&id) {
        Some(source) => condition_text(source)?,
        None => None,
    }
    .ok_or_else(|| {
        format!("${id}: no condition of conditions.yaml written as one string (a pattern)")
    })?;
    text.strip_prefix("(?i)")
        .map(str::to_string)
        .ok_or_else(|| format!("${id}: read in any case, its pattern begins with (?i)"))
}

fn check_activity(a: &ActivityRules) -> Result<(), String> {
    if a.list_cursor_characters == 0 {
        return Err("a list's cursor is at least 1 character".into());
    }
    if a.heartbeat.beats < 2 {
        return Err("a heartbeat is at least 2 beats".into());
    }
    if !(0.0..=1.0).contains(&a.heartbeat.jitter) {
        return Err("a heartbeat's jitter is 0 to 1".into());
    }
    let p = &a.prefetch;
    for name in p.says.keys().chain(&p.carries) {
        if http::HeaderName::from_lowercase(name.as_bytes()).is_err() {
            return Err(format!(
                "prefetch: {name:?} is no header name in lower case"
            ));
        }
    }
    if p.says
        .values()
        .any(|word| word.is_empty() || word.to_lowercase() != *word)
    {
        return Err("prefetch: a word a header says is in lower case, and not empty".into());
    }
    for (key, types) in [("streams", &a.streams), ("media", &a.media)] {
        for written in types {
            let essence =
                crate::content::mime_of(written).map(|mime| mime.essence_str().to_string());
            if essence.as_deref() != Some(written.as_str()) {
                return Err(format!(
                    "{key}: {written:?} is no type and subtype (or `*`) in lower case"
                ));
            }
        }
    }
    let r = &a.ready;
    if r.quiet_ms == 0
        || r.after_work_ms == 0
        || r.content_characters == 0
        || r.most_ms == 0
        || r.check_ms == 0
    {
        return Err("ready: each bound is at least 1".into());
    }
    if r.request_given_most_ms < r.quiet_ms {
        return Err("ready: request_given_most_ms is at least quiet_ms".into());
    }
    Ok(())
}
