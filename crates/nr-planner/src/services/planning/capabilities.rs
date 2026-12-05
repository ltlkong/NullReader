//! Which live kinds serve a task, in the ladder's order.

use nr_shared::model::{
    Action, EngineClass, Failure, FailureReason, Feature, Format, ScraperKind, Verb,
};
use nr_shared::proxy_pool::choice::Exits;
use nr_shared::registry::{Ladder, Needs, Snapshot};

/// The kinds a task may go to, as a ladder, by the key of the planner's configuration that names
/// them.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Rungs<'a> {
    /// `planner.ladder`.
    Ladder(&'a Ladder),
    /// A sitemap file's one kind, `planner.files_kind`, as a ladder that lists it alone.
    FileKind(&'a Ladder),
}

impl<'a> Rungs<'a> {
    /// The kinds, as a ladder.
    pub(crate) fn ladder(self) -> &'a Ladder {
        match self {
            Rungs::Ladder(ladder) | Rungs::FileKind(ladder) => ladder,
        }
    }

    /// The configuration key that names the kinds.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Rungs::Ladder(_) => "planner.ladder",
            Rungs::FileKind(_) => "planner.files_kind",
        }
    }
}

/// A kind that serves the task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Serving {
    pub scraper: ScraperKind,
    pub class: EngineClass,
    /// Its place on the ladder.
    pub rung: usize,
}

/// The kinds that serve the task, in `rungs`' order.
pub(super) fn candidates(
    snap: &Snapshot,
    formats: &[Format],
    actions: &[Action],
    rungs: Rungs<'_>,
    exits: Exits,
) -> Result<Vec<Serving>, Failure> {
    let ladder = rungs.ladder();
    let verbs = Verb::of(actions);
    let serving = |features: &[Feature]| -> Vec<Serving> {
        let needs = Needs {
            features,
            verbs: &verbs,
            formats,
        };
        snap.serving(needs, ladder)
            .into_iter()
            .filter_map(|kind| {
                Some(Serving {
                    class: snap.class_of(&kind)?,
                    rung: ladder.rung(&kind)?,
                    scraper: kind,
                })
            })
            .collect()
    };
    let able = serving(&[]);
    // The request was accepted against the same registry.
    if able.is_empty() {
        let running: Vec<&str> = snap
            .scrapers
            .keys()
            .map(nr_shared::model::ScraperKind::as_str)
            .collect();
        let listed: Vec<&str> = ladder.0.iter().map(ScraperKind::as_str).collect();
        let asked = format!(
            "formats: {}{}",
            Format::join(formats),
            if verbs.is_empty() {
                String::new()
            } else {
                let names: Vec<&str> = verbs.iter().map(|v| v.as_str()).collect();
                format!("; actions: {}", names.join(", "))
            }
        );
        let message = match rungs {
            Rungs::Ladder(_) => format!(
                "no live scraper planner.ladder lists can serve this task ({asked}); \
                 live scrapers: [{}]; planner.ladder: [{}]",
                running.join(", "),
                listed.join(", ")
            ),
            Rungs::FileKind(_) => format!(
                "planner.files_kind, {}, is not live or cannot serve this task ({asked}); \
                 live scrapers: [{}]",
                listed.join(", "),
                running.join(", ")
            ),
        };
        return Err(Failure::new(FailureReason::Unavailable, message));
    }
    if exits != Exits::Proxies {
        return Ok(able);
    }
    let through = serving(&[Feature::Proxy]);
    if through.is_empty() {
        return Err(Failure::new(
            FailureReason::Engine,
            "proxies.use_local is false, so this task must go through a proxy seed, \
             and no live scraper able to serve it can route through a proxy",
        ));
    }
    Ok(through)
}

#[cfg(test)]
#[path = "../../../tests/unit/services/planning/capabilities.rs"]
mod tests;
