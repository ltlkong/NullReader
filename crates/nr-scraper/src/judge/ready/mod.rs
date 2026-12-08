//! When a live page is ready: the one statement both engines follow.
//!
//! Engines measure; readiness is decided here, the same for every tool. The page is still loading
//! while any reason holds, and the first is reported, in this order: `document-loading`,
//! `navigating`, `requests-open`, `busy`, `unread`, `new-content`, `blank`, `loaders-in-view`,
//! `loaders-shown`, `dom-growing`.
//!
//! The only bounds are `most_ms` and the step deadline; a page still loading then is incomplete. A
//! check the page shows has its own, within them ([`ReadyRules::check_over_at`]).
//! More than [`MOST_REDIRECTS`] commits is a navigation loop, given up at once. Nothing waits here:
//! [`Readiness::next_change`] says when a time-based reason changes.

mod activity;

use std::time::Duration;

use tokio::time::Instant;

use crate::judge::facts::{Loaders, Measurements};
use crate::judge::seed::ReadyRules;

pub use self::activity::{Activity, Counted, OpenData, Runs, Sent};

/// What a page given up for navigating on and on is said to have done.
pub const KEPT_NAVIGATING: &str = "kept-navigating";

/// The most redirects a request is followed through, the browsers' own limit. It is also the most
/// documents a main frame commits in one step before it counts as a navigation loop.
pub const MOST_REDIRECTS: usize = 20;

/// Why a live page is still loading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, strum::IntoStaticStr)]
#[strum(serialize_all = "kebab-case")]
pub enum Loading {
    /// Its main frame's document is not parsed yet.
    DocumentLoading,
    /// Its main frame is on its way to another document.
    Navigating,
    /// A request of its activity is on its way, the newest younger than the time a request is
    /// given.
    RequestsOpen,
    /// Its main thread is at work, or idle only a moment since its last work.
    Busy,
    /// The probe has not read the page since a request of its activity last ended, since an act of
    /// the request's own, or since the walk brought the loaders in its view back.
    Unread,
    /// The last reading found content the one before did not.
    NewContent,
    /// It shows too little content, its last work only a moment ago.
    Blank,
    /// The view shows a loader the walk brought back while a data request to its own site is on its
    /// way.
    LoadersInView,
    /// A page not laid out shows a loader by its style while a data request to its own site is on
    /// its way.
    LoadersShown,
    /// A renderer's page changed its DOM between its last two readings, and it still grows: a
    /// change that brought no new content `no_content_strikes` readings running is animation.
    DomGrowing,
}

impl Loading {
    /// The reason's name, as the module's list writes it (`document-loading`, `requests-open`,
    /// ...).
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    /// The rule a page judged incomplete for it is said to be held by.
    pub fn rule(self) -> String {
        format!("live-{}", self.as_str())
    }

    /// The reason a judgement's rule names, if it is one of these.
    pub fn of_rule(rule: &str) -> Option<Self> {
        let reason = rule.strip_prefix("live-")?;
        ALL.into_iter().find(|l| l.as_str() == reason)
    }
}

const ALL: [Loading; 10] = [
    Loading::DocumentLoading,
    Loading::Navigating,
    Loading::RequestsOpen,
    Loading::Busy,
    Loading::Unread,
    Loading::NewContent,
    Loading::Blank,
    Loading::LoadersInView,
    Loading::LoadersShown,
    Loading::DomGrowing,
];

/// Whether a live page is ready, at the moment it was measured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readiness {
    /// Why it is still loading; `None`: it is ready.
    pub loading: Option<Loading>,
    /// How long from that moment until a reason that depends on time alone changes, if one does.
    pub next_change: Option<Duration>,
}

/// How long until `elapsed` reaches `bound`, when it has not yet.
fn until(elapsed: Option<u64>, bound: u64) -> Option<Duration> {
    elapsed
        .filter(|e| *e < bound)
        .map(|e| Duration::from_millis(bound - e))
}

/// Whether a page is at rest as the rules read it (`$at-rest`).
pub(super) fn at_rest(m: Option<&Measurements>, loading: Option<Loading>) -> bool {
    m.and_then(|m| m.reading.as_ref())
        .is_some_and(|r| loading.is_none() && r.shown_characters >= 1)
}

impl ReadyRules {
    /// The most a document the page commits may take to become ready (`most_ms`).
    pub fn most(&self) -> Duration {
        Duration::from_millis(self.most_ms)
    }

    /// When a check the page was found showing at `found` is past its bound: `check_ms` after it,
    /// or, while an anti-bot vendor's request is on its way (`vendor_working`: its script still
    /// works), `check_more_ms` more (2026-12-07: the previous project's bound of a check,
    /// a round of its vendor's sensors).
    pub fn check_over_at(&self, found: Instant, vendor_working: bool) -> Instant {
        let more = if vendor_working { self.check_more_ms } else { 0 };
        found + Duration::from_millis(self.check_ms.saturating_add(more))
    }

    /// How long a page's main thread goes without an idle moment before it counts as idle.
    pub fn busy_long(&self) -> Duration {
        Duration::from_millis(self.quiet_ms)
    }

    /// How long a request of a page whose document took `document_ms` to come holds it while on its
    /// way, ms.
    pub fn request_given_ms(&self, document_ms: u64) -> u64 {
        document_ms.clamp(self.quiet_ms, self.request_given_most_ms)
    }

    /// Whether the page measured `m` kept navigating.
    pub fn kept_navigating(&self, m: &Measurements) -> bool {
        m.documents > MOST_REDIRECTS as u64
    }

    /// Whether the page measured `m` is ready.
    pub fn of(&self, m: &Measurements) -> Readiness {
        let quiet = self.quiet_ms;
        // No document came yet: its document is loading, and its requests are given no time of
        // their own.
        let given = m.document_ms.map(|d| self.request_given_ms(d));
        let r = m.reading.as_ref();
        // Its last work: of its main thread as the probe read it, or an end of a request of its
        // activity, whichever came last.
        let since_work = r.and_then(|r| match (r.since_work_ms, m.since_activity_ended_ms) {
            (Some(thread), Some(requests)) => Some(thread.min(requests)),
            (thread, requests) => thread.or(requests),
        });
        let busy_long = r.is_some_and(|r| r.unidled_work && r.busy_ms < quiet);
        let just_idle = r
            .is_some_and(|r| !r.unidled_work && since_work.is_some_and(|s| s < self.after_work_ms));
        let holds = |l: Loading| match l {
            Loading::DocumentLoading => !m.document_loaded,
            Loading::Navigating => m.navigating,
            Loading::RequestsOpen => {
                m.requests_open >= 1 && m.newest_request_ms.zip(given).is_some_and(|(n, g)| n < g)
            }
            Loading::Busy => busy_long || just_idle,
            Loading::Unread => m.unread == Some(true),
            Loading::NewContent => r.is_some_and(|r| r.new_content >= 1),
            Loading::Blank => r.is_some_and(|r| {
                r.content_characters < self.content_characters
                    && since_work.is_some_and(|s| s < quiet)
            }),
            Loading::LoadersInView => {
                r.is_some_and(|r| matches!(r.loaders, Loaders::BroughtBack(n) if n >= 1))
                    && m.own_data_open >= 1
            }
            Loading::LoadersShown => {
                r.is_some_and(|r| matches!(r.loaders, Loaders::Shown(n) if n >= 1))
                    && m.own_data_open >= 1
                    && m.parts_held == 0
            }
            Loading::DomGrowing => r.is_some_and(|r| r.dom_growing == Some(true)),
        };
        let loading = ALL.into_iter().find(|l| holds(*l));
        // When a test of an elapsed time turns.
        let next_change = [
            given.and_then(|g| until(m.newest_request_ms, g)),
            r.and_then(|r| {
                if r.unidled_work {
                    until(Some(r.busy_ms), quiet)
                } else {
                    until(since_work, self.after_work_ms)
                }
            }),
            until(since_work, quiet),
        ]
        .into_iter()
        .flatten()
        .min();
        Readiness {
            loading,
            next_change,
        }
    }

    /// What the page measured `m` was found to be by the test of `loading`, for a failure that says
    /// why the page was not ready.
    pub fn read(&self, loading: Loading, m: &Measurements) -> String {
        // `-`: none (no request open, no work yet, a tool that does not tell it).
        let n = |v: Option<u64>| v.map_or("-".to_string(), |v| v.to_string());
        let f = |v: Option<bool>| v.map_or("-".to_string(), |v| v.to_string());
        let r = m.reading.as_ref();
        // What a reason that reads the probe found, once the page was read.
        let read = |what: &dyn Fn(&crate::judge::facts::Probed) -> String| {
            r.map_or("not read yet".to_string(), what)
        };
        match loading {
            Loading::DocumentLoading => format!("document_loaded {}", m.document_loaded),
            Loading::Navigating => format!("navigating {}", m.navigating),
            Loading::RequestsOpen => format!(
                "requests_open {}, newest_request_ms {}, document_ms {}",
                m.requests_open,
                n(m.newest_request_ms),
                n(m.document_ms)
            ),
            Loading::Busy => read(&|r| {
                format!(
                    "unidled_work {}, busy_ms {}, since_work_ms {}, since_activity_ended_ms {}",
                    r.unidled_work,
                    r.busy_ms,
                    n(r.since_work_ms),
                    n(m.since_activity_ended_ms)
                )
            }),
            Loading::Unread => format!("unread {}", f(m.unread)),
            Loading::NewContent => read(&|r| format!("new_content {}", r.new_content)),
            Loading::Blank => read(&|r| {
                format!(
                    "content_characters {}, since_work_ms {}, since_activity_ended_ms {}",
                    r.content_characters,
                    n(r.since_work_ms),
                    n(m.since_activity_ended_ms)
                )
            }),
            Loading::LoadersInView | Loading::LoadersShown => read(&|r| {
                let loaders = match r.loaders {
                    Loaders::BroughtBack(n) => format!("loaders_brought_back {n}"),
                    Loaders::Shown(n) => format!("loaders_shown {n}"),
                };
                format!(
                    "{loaders}, own_data_open {}, parts_held {}",
                    m.own_data_open, m.parts_held
                )
            }),
            Loading::DomGrowing => read(&|r| format!("dom_growing {}", f(r.dom_growing))),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/ready/mod.rs"]
mod tests;
