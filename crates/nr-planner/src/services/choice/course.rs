//! What a task's ended routes showed, used to choose its next routes. Pure.
//!
//! A refused new-visitor or warm route makes later routes climb the ladder, or at the top use an exit
//! not yet refused; a refused session blames the session only. An address refusal does not climb:
//! same kind, other exit. A kind left out by its row is dropped for the task, and a dead session is
//! lent to none of its next routes.

use std::collections::HashMap;

use nr_shared::learning::State;
use nr_shared::model::{Failure, GroupKey, Refusal, ScraperKind, Step, StepRecord};
use nr_shared::tasks::TaskSnapshot;
use nr_shared::tasks::ends::{self, Ends, LeavesOut, Mark};

/// A route as the task tried it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RouteId {
    pub scraper: ScraperKind,
    pub state: State,
    pub exit: Option<String>,
    pub session: Option<String>,
}

/// A route of the task still running: its kind through its exit (a seed's id; none: directly).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct UnderWay {
    pub scraper: ScraperKind,
    pub exit: Option<String>,
}

impl UnderWay {
    pub(crate) fn of(step: &Step) -> UnderWay {
        UnderWay {
            scraper: step.scraper.clone(),
            exit: step.proxy.as_ref().map(|p| p.id.clone()),
        }
    }
}

/// A step of the task that ended without the page.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ended<'a> {
    pub step: &'a Step,
    pub failure: &'a Failure,
    pub record: Option<&'a StepRecord>,
}

impl Ended<'_> {
    /// The route it took.
    pub(crate) fn route(&self) -> RouteId {
        // What the step was to the site, as it reported it; one given up unreported, as the planner
        // set it.
        let state = self.record.map_or(self.step.route.state(), |o| o.state);
        let exit = self
            .record
            .and_then(|o| o.proxy_id.clone())
            .or_else(|| self.step.proxy.as_ref().map(|p| p.id.clone()));
        let session = match state {
            State::Session => self.step.route.session(),
            State::New | State::Warm => None,
        };
        RouteId {
            scraper: self.step.scraper.clone(),
            state,
            exit,
            session: session.map(|s| s.storage_key.clone()),
        }
    }
}

/// The steps of `task` that ended without the page, in the order set.
pub(crate) fn ended(task: &TaskSnapshot) -> Vec<Ended<'_>> {
    let Some(plan) = &task.plan else {
        return Vec::new();
    };
    plan.steps
        .iter()
        .filter_map(|step| {
            let record = task.attempts.iter().find(|a| a.step_id == step.id);
            let failure = match record {
                Some(o) => o.failure.as_ref()?,
                None => &task.given_up.iter().find(|g| g.step_id == step.id)?.failure,
            };
            Some(Ended {
                step,
                failure,
                record,
            })
        })
        .collect()
}

/// The steps of `task` still running: set, neither reported nor given up.
pub(crate) fn running(task: &TaskSnapshot) -> Vec<&Step> {
    let Some(plan) = &task.plan else {
        return Vec::new();
    };
    plan.steps
        .iter()
        .filter(|step| !task.attempts.iter().any(|a| a.step_id == step.id))
        .filter(|step| !task.given_up.iter().any(|g| g.step_id == step.id))
        .collect()
}

/// What a task's ended routes showed.
#[derive(Debug, Clone, Default)]
pub(crate) struct Course {
    /// The new visitors and warm routes refused on the task, each once, in the order refused.
    pub refusals: Vec<RouteId>,
    /// By exit (none: directly): how often a route erred through it or was refused through it as a
    /// new visitor or warm route.
    pub avoided_exits: HashMap<Option<String>, usize>,
    /// The kinds left out of the task ([`LeavesOut::Kind`]).
    pub kinds_left_out: Vec<ScraperKind>,
    /// Seeds its routes slowed on the site.
    pub slowed: Vec<String>,
    /// Seeds its routes found down.
    pub down: Vec<String>,
    /// The groups of seeds whose proxies would not open the way to the site.
    pub left_out: Vec<GroupKey>,
    /// The sessions its routes found dead (storage keys).
    pub dead_sessions: Vec<String>,
    /// The warm states its warm routes found gone: their kind through their exit.
    pub warm_gone: Vec<(ScraperKind, Option<String>)>,
    /// Why the task ends now, with the failure it ends with.
    pub ends: Option<Failure>,
}

impl Course {
    /// What `ended`, a task's ended steps in the order set, showed.
    pub(crate) fn of(ended: &[Ended<'_>], serving_exits: usize) -> Course {
        let mut course = Course::default();
        let mut site_errors: Vec<(u16, Option<String>)> = Vec::new();
        for end in ended {
            let route = end.route();
            let row = ends::of(end.failure);
            if row.leaves_out == LeavesOut::Kind && !course.kinds_left_out.contains(&route.scraper)
            {
                course.kinds_left_out.push(route.scraper.clone());
            }
            let refused_route =
                row.refused == Some(Refusal::Visitor) && route.state != State::Session;
            if row.changes_exit || refused_route {
                *course.avoided_exits.entry(route.exit.clone()).or_default() += 1;
            }
            if row.leaves_out == LeavesOut::WarmRoute {
                course
                    .warm_gone
                    .push((route.scraper.clone(), route.exit.clone()));
            }
            if let (Some(mark), Some(seed)) = (row.marks, &route.exit) {
                match mark {
                    Mark::Slowed => course.slowed.push(seed.clone()),
                    Mark::Down => course.down.push(seed.clone()),
                    Mark::LeftOut => {
                        let group = end.step.proxy.as_ref().and_then(|p| p.group.as_deref());
                        course.left_out.push(GroupKey::of(seed, group));
                    }
                }
            }
            if let Some(session) = end.step.route.session()
                && row.kills_session
            {
                course.dead_sessions.push(session.storage_key.clone());
            }
            if matches!(row.ends, Ends::OwnAnswer)
                && let Some(status) = end.record.and_then(|o| o.http_status)
            {
                site_errors.push((status, route.exit.clone()));
                let replies: Vec<(u16, Option<&str>)> = site_errors
                    .iter()
                    .map(|(status, exit)| (*status, exit.as_deref()))
                    .collect();
                if let Some(words) = ends::own_answer(&replies, serving_exits) {
                    course.ends.get_or_insert(Failure {
                        message: words,
                        ..end.failure.clone()
                    });
                }
            }
            if refused_route && !course.refusals.contains(&route) {
                course.refusals.push(route);
            }
        }
        course
    }

    /// Whether a new visitor or warm route of `kind` was refused on the task through `exit`.
    pub(crate) fn refused_through(&self, kind: &ScraperKind, exit: Option<&str>) -> bool {
        self.refusals
            .iter()
            .any(|route| route.scraper == *kind && route.exit.as_deref() == exit)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/course.rs"]
mod tests;
