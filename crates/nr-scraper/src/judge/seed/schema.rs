//! The seed files besides the rules, as written (and as Valkey keeps them, JSON of the same shape).

use std::collections::BTreeMap;

use nr_shared::model::CheckId;
use serde::{Deserialize, Serialize};

/// A list a part of the judge reads by its id (`lists.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct List {
    /// The list's name, which rules and the probe read it by.
    pub id: String,
    /// Words found anywhere in the text read, in any ASCII case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<String>>,
    /// Patterns, one of them found.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patterns: Option<Vec<String>>,
    /// CSS selectors, an element one of them matches.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selectors: Option<Vec<String>>,
    /// What is named (a language's code, say), each with its names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub names: Option<BTreeMap<String, Vec<String>>>,
}

/// A condition several rules read (`conditions.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamedCondition {
    /// The condition's name, read as the variable `$<id>`.
    pub id: String,
    /// The XPath expression.
    pub xpath: String,
}

/// A vendor a rule may name (`vendors.yaml`), and how its requests and scripts are told
/// ([`crate::judge::Interception`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vendor {
    /// The vendor's name, which rules name it by.
    pub id: String,
    /// Its own hosts, each with its subdomains, or a host only under a path (one that serves much
    /// else).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<VendorHost>,
    /// Patterns of the paths it serves on any site's host.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// Patterns of what its script's own text says of itself, wherever a site serves it from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scripts: Vec<String>,
    /// Where its pages draw each kind of check they show, by the check's id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub checks: BTreeMap<CheckId, String>,
}

/// A vendor's host: all of it, or only under `path`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum VendorHost {
    /// The whole host, with its subdomains.
    Whole(String),
    /// Only the part of a host that serves much else under `path`.
    Under {
        /// The host.
        host: String,
        /// The path the vendor's part of the host is under.
        path: String,
    },
}

/// The interception seed (`interception.yaml`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InterceptionSeed {
    /// The request rules of the seed's own, each with why it is there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block: Vec<Intercept>,
    /// The fewest characters of a site's brand (the first label of its registrable domain) that
    /// finds its sister sites, from the one directory that gives it: a site whose registrable
    /// domain holds the brand is the same site to a page that sends only its own site's requests,
    /// and to readiness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sister_brand_characters: Option<usize>,
    /// The shared hosting domains, each with why it is there: a host that is one of them or under
    /// one serves a site's own files and holds no brand, so it is no other site to a page that
    /// sends only its own site's requests, nor to readiness.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared_hosting: Vec<SharedHosting>,
}

/// An item of the interception seed's `shared_hosting`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedHosting {
    /// The domain, a host name in lower case: it and every host under it.
    pub domain: String,
    /// Why it is there: whose hosting it is, and what a site serves from it.
    pub why: String,
}

/// An item of the interception seed's `block`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intercept {
    /// The item's name.
    pub id: String,
    /// One request rule of the seed's own, in the lists' syntax, naming the types of request it
    /// takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// In place of `rule`: one in the same syntax naming requests that bring media, by the types it
    /// names (`||host/path$xhr,media`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<String>,
    /// Why the rule is there: what the requests it names bring a page, and where they were seen.
    pub why: String,
    /// A CSS selector of what a page keeps standing where a request the item's rule failed would
    /// have drawn (a player's placeholder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves: Option<String>,
}

/// A kind of check a challenge is (`checks.yaml`), and how a visitor gets past it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// The check's name, which rules, vendors and solver units name it by.
    pub id: CheckId,
    /// How a visitor gets past it.
    pub passes: Passes,
}

/// How a visitor gets past a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Passes {
    /// With no hand on the page, only by waiting: what a browser waits out.
    Unattended,
    /// By acting on it: a press of its one button, an answer to what it asks (a consent, a market).
    ByActing,
    /// Only by a person (a puzzle, a press held).
    ByAPerson,
}

/// Which of a live page's requests are its activity (`activity.yaml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityRules {
    /// What a keep-alive or a poll is: a place asked again and again at a steady pace.
    pub heartbeat: Heartbeat,
    /// A place whose scripts, style sheets and data requests ended this many readings running with
    /// no new content after them is no activity (until one brings some); a renderer's DOM that
    /// changed this many readings running with no new content changes as animation, not growth
    /// (until a change brings some).
    pub no_content_strikes: u8,
    /// The statuses with which a site refused one of the page's own data requests (a reset is one
    /// too).
    pub refused: Vec<Statuses>,
    /// The fewest characters of a value that says where a list goes on (a cursor).
    pub list_cursor_characters: usize,
    /// The names under which a data request's body carries a list's cursor.
    pub list_cursor_fields: Vec<String>,
    /// What tells a request is a prefetch by its headers alone.
    pub prefetch: Prefetch,
    /// The types (a `Content-Type`'s type and subtype, in lower case; `type/*` names each of its
    /// subtypes) of a stream's reply: a data request answered `2xx` with one is the page's
    /// activity until its first bytes come, a live channel from then
    /// ([`crate::judge::Activity::began`]).
    pub streams: Vec<String>,
    /// The types, written as `streams`' are, of a reply that brings media (video, audio, a
    /// stream's manifest): a data request answered `2xx` with one is the page's activity until its
    /// first bytes come, none from then, as a stream is ([`crate::judge::Activity::began`]).
    pub media: Vec<String>,
    /// The bounds of when a live page is ready (`crate::judge::ready`).
    pub ready: ReadyRules,
}

/// What tells a request is a prefetch by its headers alone, whatever its tool named it
/// ([`crate::judge::RequestKind::told`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Prefetch {
    /// A header, by its name (in lower case), whose value holds this word.
    pub says: BTreeMap<String, String>,
    /// A header, by its name (in lower case), that says it by being sent at all.
    pub carries: Vec<String>,
}

/// The bounds of when a live page is ready.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadyRules {
    /// A request of its activity, its main thread's busy spell and a blank page's last work hold it
    /// for this long, ms.
    pub quiet_ms: u64,
    /// The longest a request of its activity holds it however slowly its document came, ms.
    pub request_given_most_ms: u64,
    /// Its main thread is idle only this long after its last work, ms.
    pub after_work_ms: u64,
    /// Fewer characters of content than this, it is blank.
    pub content_characters: u64,
    /// The most a document the page commits may take to become ready, ms: each its own, from its
    /// commit.
    pub most_ms: u64,
    /// The most a check the page shows (one judged `challenged`) is given to pass, ms, from when
    /// it was found.
    pub check_ms: u64,
    /// And at most this much more while an anti-bot vendor's request is on its way, ms.
    pub check_more_ms: u64,
}

/// A place asked `beats` times, each gap at least `least_gap_ms` and the gaps within `jitter` of
/// each other.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Heartbeat {
    /// How many times the place is asked.
    pub beats: usize,
    /// The shortest gap between two of its requests, ms.
    pub least_gap_ms: u64,
    /// How far the gaps may differ from each other, as a fraction of the longest.
    pub jitter: f64,
}

/// A status, or a range of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Statuses {
    /// One status.
    One(u16),
    /// The statuses from the first to the last, both included.
    Range([u16; 2]),
}

impl Statuses {
    /// Whether `status` is this one, or within this range.
    pub fn contains(self, status: u16) -> bool {
        match self {
            Statuses::One(s) => s == status,
            Statuses::Range([first, last]) => (first..=last).contains(&status),
        }
    }
}

/// The in-page probe's parameters (`probe.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeParams {
    /// Shown characters (and content characters) are counted to this.
    pub shown_counted: u32,
    /// A loader by name shows at most this many characters.
    pub loader_text_max: u32,
    /// A node whose text or children, or an image or a link whose address, is put in place this
    /// many times is an animation, not content.
    pub rewrites_animated: u32,
    /// What a loader is.
    pub loaders: Loaders,
}

/// What a loader is to the probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Loaders {
    /// A loader by its name (tag, class, id, an svg's symbol): a JavaScript pattern, in any case,
    /// or the pattern of `conditions.yaml` a rule's `named` sign reads too, `$<id>` (its leading
    /// `(?i)` the any case); the compiled seed holds the pattern itself.
    pub named: String,
    /// What a loader by name is not, holds none of and is not in (a CSS selector).
    pub controls: String,
}
