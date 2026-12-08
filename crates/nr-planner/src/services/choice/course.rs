//! What a task's ended routes showed, used to choose its next routes. Pure.
//!
//! A refused new-visitor or warm route makes later routes climb the ladder, or at the top use an exit
//! not yet refused; a refused session blames the session only. A refused visitor is its kind's: it
//! counts on no exit and no exit group (owner, 2026-12-08). An address refusal does not climb: same
//! kind, other exit, and it counts on its exit and its exit's group, for the preferences. A kind left
//! out by its row is dropped for the task, and a dead session is lent to none of its next routes.
//!
//! The climb: where a task goes after the site refused one of its routes. A refusal counts against
//! its kind (a failed check or block, not an exit-address refusal, slowdown or fault). The task
//! climbs from its highest refusal to a higher kind on `planner.ladder`. At the top it stays and
//! tries exits it was not refused through; when none are left it fails. A refused session blames
//! the session, not the kind.

use std::cmp::Reverse;
use std::collections::HashMap;

use nr_shared::learning::State;
use nr_shared::model::{Failure, GroupKey, Refusal, ScraperKind, Step, StepRecord};
use nr_shared::registry::Ladder;
use nr_shared::tasks::TaskSnapshot;
use nr_shared::tasks::ends::{self, Ends, LeavesOut, Mark};

use super::Kind;
use super::routes::Route;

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
            State::New | State::Warm | State::Cached => None,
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
    /// By exit (none: directly): how often a route ended through it for a reason whose row changes
    /// the exit: it erred through it, or the site denied its address.
    pub avoided_exits: HashMap<Option<String>, usize>,
    /// By exit group: how often the site denied the address of one of its seeds (2026-12-07).
    /// A refused visitor counts on no group (owner, 2026-12-08).
    pub refused_groups: HashMap<GroupKey, usize>,
    /// The kinds left out of the task ([`LeavesOut::Kind`]).
    pub kinds_left_out: Vec<ScraperKind>,
    /// Seeds its routes slowed on the site, or held up on the way to it.
    pub slowed: Vec<String>,
    /// Seeds its routes found down.
    pub down: Vec<String>,
    /// The groups of seeds whose proxies would not open the way to the site.
    pub left_out: Vec<GroupKey>,
    /// The sessions its routes found dead (storage keys).
    pub dead_sessions: Vec<String>,
    /// The warm states its warm routes found gone: their kind through their exit.
    pub warm_gone: Vec<(ScraperKind, Option<String>)>,
    /// Its cached route found its stored page gone ([`LeavesOut::CachedRoute`]).
    pub cached_gone: bool,
    /// Why the task ends now, with the failure it ends with.
    pub ends: Option<Failure>,
}

impl Course {
    /// What `ended`, a task's ended steps in the order set, showed, `serving_groups` exit groups
    /// serving the site ([`ends::own_answer`]).
    pub(crate) fn of(ended: &[Ended<'_>], serving_groups: usize) -> Course {
        let mut course = Course::default();
        // Each site error's status and the exit group it came through (none: directly).
        let mut site_errors: Vec<(u16, Option<GroupKey>)> = Vec::new();
        for end in ended {
            let route = end.route();
            let row = ends::of(end.failure);
            if row.leaves_out == LeavesOut::Kind && !course.kinds_left_out.contains(&route.scraper)
            {
                course.kinds_left_out.push(route.scraper.clone());
            }
            // A new visitor or warm route refused is its kind's: it climbs, and counts on no exit
            // (owner, 2026-12-08).
            let refused_route =
                row.refused == Some(Refusal::Visitor) && route.state != State::Session;
            if row.changes_exit {
                *course.avoided_exits.entry(route.exit.clone()).or_default() += 1;
            }
            let group = |seed: &str| {
                GroupKey::of(
                    seed,
                    end.step.proxy.as_ref().and_then(|p| p.group.as_deref()),
                )
            };
            if row.refused == Some(Refusal::Address)
                && let Some(seed) = &route.exit
            {
                *course.refused_groups.entry(group(seed)).or_default() += 1;
            }
            if row.leaves_out == LeavesOut::WarmRoute {
                course
                    .warm_gone
                    .push((route.scraper.clone(), route.exit.clone()));
            }
            if row.leaves_out == LeavesOut::CachedRoute {
                course.cached_gone = true;
            }
            let late = end.record.and_then(|o| o.late.as_ref());
            if let (Some(mark), Some(seed)) = (ends::exit_mark(end.failure, late), &route.exit) {
                match mark {
                    Mark::Slowed | Mark::HeldUp => course.slowed.push(seed.clone()),
                    Mark::Down => course.down.push(seed.clone()),
                    Mark::LeftOut => course.left_out.push(group(seed)),
                    // An address denied: counted among the exits avoided and the groups refused
                    // through.
                    Mark::Refused => {}
                }
            }
            // A session the step left dead (its row kills it, or its page met a check first) is
            // lent to none of the task's next routes.
            if let Some(session) = end.step.route.session()
                && ends::session_dies(
                    Some(end.failure),
                    end.record.and_then(|o| o.passed_check.as_ref()),
                )
            {
                course.dead_sessions.push(session.storage_key.clone());
            }
            if matches!(row.ends, Ends::OwnAnswer)
                && let Some(status) = end.record.and_then(|o| o.http_status)
            {
                site_errors.push((status, route.exit.as_deref().map(group)));
                let replies: Vec<(u16, Option<&GroupKey>)> = site_errors
                    .iter()
                    .map(|(status, group)| (*status, group.as_ref()))
                    .collect();
                if let Some(words) = ends::own_answer(&replies, serving_groups) {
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

/// A new visitor or warm route the site refused, which the task's next route climbs from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refused {
    pub scraper: ScraperKind,
    pub state: State,
    /// Its kind's place on the ladder.
    pub rung: usize,
}

/// The refusal the task's next route climbs from.
pub(crate) fn refused(course: &Course, ladder: &Ladder) -> Option<Refused> {
    course
        .refusals
        .iter()
        .filter_map(|route| {
            let rung = ladder.rung(&route.scraper)?;
            Some(Refused {
                scraper: route.scraper.clone(),
                state: route.state,
                rung,
            })
        })
        .max_by_key(|refused| refused.rung)
}

/// The kind a refused route climbs to, and how it was found.
#[derive(Debug)]
pub(super) struct Climbed<'k> {
    pub to: &'k Kind,
    how: How<'k>,
}

#[derive(Debug)]
enum How<'k> {
    /// The highest kind above, which has a free place.
    Highest,
    /// The next one down that has a free place: the highest has none.
    NextDown { highest: &'k Kind },
    /// No kind above has a free place: the highest, which waits for one.
    Waits,
    /// No kind above is left: the same kind, through an exit none of its routes on the task was
    /// refused through.
    OtherExit,
}

/// Where `refused` climbs to among the kinds of `routes`, by what `course` showed.
pub(super) fn climb<'k>(
    routes: &[&Route<'k>],
    refused: &Refused,
    course: &Course,
) -> Option<Climbed<'k>> {
    let mut above: Vec<&'k Kind> = Vec::new();
    for route in routes {
        let kind = route.kind;
        if kind.rung > refused.rung && !above.iter().any(|k| k.scraper == kind.scraper) {
            above.push(kind);
        }
    }
    above.sort_by_key(|kind| Reverse(kind.rung));
    let Some(&highest) = above.first() else {
        let again = routes.iter().find(|route| {
            route.kind.scraper == refused.scraper && not_refused_through(route, course)
        })?;
        return Some(Climbed {
            to: again.kind,
            how: How::OtherExit,
        });
    };
    Some(match above.iter().find(|kind| !kind.full) {
        Some(free) if free.scraper == highest.scraper => Climbed {
            to: highest,
            how: How::Highest,
        },
        Some(free) => Climbed {
            to: free,
            how: How::NextDown { highest },
        },
        None => Climbed {
            to: highest,
            how: How::Waits,
        },
    })
}

/// Whether no route of `route`'s kind was refused on the task through its exit.
fn not_refused_through(route: &Route<'_>, course: &Course) -> bool {
    !course.refused_through(&route.kind.scraper, route.exit_id())
}

impl Climbed<'_> {
    /// Whether the climb takes `route`.
    pub(super) fn takes(&self, route: &Route<'_>, course: &Course) -> bool {
        route.kind.scraper == self.to.scraper
            && (!matches!(self.how, How::OtherExit) || not_refused_through(route, course))
    }

    /// Why the route climbed to is chosen, its `expectation` said after.
    pub(super) fn because(&self, refused: &Refused, expectation: &str) -> String {
        let from = format!(
            "the site refused {} ({})",
            refused.scraper,
            refused.state.as_str()
        );
        match self.how {
            How::Highest => format!(
                "{from}: the highest kind above it on the ladder with a free place, {expectation}"
            ),
            How::NextDown { highest } => format!(
                "{from}: {}, the highest kind above it on the ladder, has no free place; \
                 the next one down that has one, {expectation}",
                highest.scraper
            ),
            How::Waits => format!(
                "{from}: no kind above it on the ladder has a free place; the highest, \
                 which waits for its place, {expectation}"
            ),
            How::OtherExit => format!(
                "{from}: no kind above it on the ladder is left; the same kind, through an \
                 exit none of its routes was refused through, {expectation}"
            ),
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/course.rs"]
mod tests;
