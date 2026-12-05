//! What a planner's pick of a task comes to, from what was gathered ([`super::PlanningService`]).

use std::sync::Arc;

use nr_shared::learning::Learned;
use nr_shared::model::{
    EngineClass, Failure, FailureReason, Plan, ScraperKind, SiteActions, SiteKeys, StepId, TaskEnd,
    TaskSpec, WaitedOn,
};
use nr_shared::producer::Assignment;
use nr_shared::proxy_pool::choice::{Exits, ProxyCandidate};
use nr_shared::registry::Ladder;
use nr_shared::sessions::PooledSession;
use nr_shared::tasks::TaskSnapshot;
use nr_shared::tasks::ends;

use super::{Planned, build};
use crate::services::choice::climb;
use crate::services::choice::course::{self, Course, Ended, UnderWay};
use crate::services::choice::time::{Kept, TimeLeft};
use crate::services::choice::{self, Chosen, Exit, Input, Kind, NoRoute, conditions, routes};

/// The session the pool lends a kind, but those of the given storage keys.
pub(super) type Lend<'a> =
    dyn Fn(&ScraperKind, EngineClass, bool, &[String]) -> Option<Arc<PooledSession>> + 'a;

/// What a pick of a task plans from.
pub(super) struct Pick<'a> {
    pub spec: &'a TaskSpec,
    /// The task as read whole, for one planned before.
    pub task: Option<&'a TaskSnapshot>,
    pub site: SiteKeys,
    /// The site actions the task is given ([`crate::services::sites`]), which a plan made now
    /// keeps.
    pub site_actions: Option<SiteActions>,
    /// The kinds that serve the task, with what each could carry but the session the pool would
    /// lend it.
    pub kinds: Vec<Kind>,
    pub lend: &'a Lend<'a>,
    /// `planner.ladder`, which a refused route climbs.
    pub ladder: &'a Ladder,
    pub seeds: &'a [ProxyCandidate],
    /// Where the site may be reached from.
    pub exits: Exits,
    pub learned: &'a Learned,
    /// `proxies.site_limit`.
    pub limit: u64,
    /// `proxies.seed_limit`.
    pub seed_limit: u64,
    /// The lifetime measured for the site's sessions.
    pub lifetime_ms: Option<u64>,
    /// What the plan says when no route added carries a session though the site has some
    /// ([`nr_shared::sessions::Picked::note`]).
    pub sessions_left_out: Option<String>,
    /// Who makes each requested format on each kind.
    pub work: &'a [(ScraperKind, Assignment)],
    pub now_ms: u64,
    /// What the task has left (ms).
    pub budget_ms: u64,
    /// What the task keeps back of it for the parse its formats need (`super::parses`).
    pub kept: Option<Kept>,
}

/// What `pick` comes to.
pub(super) fn planned(pick: Pick<'_>) -> Planned {
    let planned = pick.task.and_then(|t| t.plan.as_ref());
    let ended = pick.task.map_or_default(course::ended);
    let running = pick.task.map_or_default(course::running);
    let serving_exits = if pick
        .seeds
        .iter()
        .any(|s| s.kind() == nr_shared::model::ProxyKind::Rotating)
    {
        usize::MAX
    } else {
        pick.seeds.len().max(1)
    };
    let course = Course::of(&ended, serving_exits);
    if let Some(failure) = course.ends.clone() {
        return Planned::Fail(failure, TaskEnd::OwnAnswer);
    }
    let heard: &[StepId] = planned.map_or(&[], |p| &p.heard);
    let new_ends: Vec<&Ended<'_>> = ended
        .iter()
        .filter(|e| !heard.contains(&e.step.id))
        .collect();
    // The step its scraper told late, while the plan has not weighed one.
    let late = pick
        .task
        .and_then(|t| t.late)
        .filter(|_| planned.is_none_or(|p| p.late.is_none()));
    if running.is_empty() && pick.budget_ms == 0 {
        return Planned::Deadline;
    }

    // Each kind lent the session the pool would lend it, but those a route of the task found dead.
    let kinds: Vec<Kind> = pick
        .kinds
        .iter()
        .map(|kind| Kind {
            session: kind
                .accepts_session
                .then(|| {
                    (pick.lend)(
                        &kind.scraper,
                        kind.class,
                        kind.accepts_proxy,
                        &course.dead_sessions,
                    )
                })
                .flatten(),
            ..kind.clone()
        })
        .collect();
    // The kinds no exit can carry, and why.
    let unrouted: Vec<String> = kinds
        .iter()
        .filter_map(|kind| {
            let why = routes::unrouted(kind, pick.seeds, pick.exits)?;
            Some(format!("{}: {why}", kind.scraper))
        })
        .collect();
    if running.is_empty() && unrouted.len() == kinds.len() {
        return Planned::Fail(no_exit(&unrouted), TaskEnd::NoRoute);
    }
    // The exits heavy routes may not go out through, those no route may go out through by their
    // marks, and why.
    let unplaced = conditions::unplaced_exits(&kinds, pick.seeds, pick.exits);
    let marked = conditions::marked_exits(&kinds, pick.seeds, pick.exits, &course);
    let left_out: Vec<String> = unrouted
        .iter()
        .map(|why| format!("no exit can carry {why}"))
        .chain(
            unplaced
                .iter()
                .map(|(id, why)| format!("no heavy route through {id}: {why}")),
        )
        .chain(
            marked
                .iter()
                .map(|(id, why)| format!("no route through {id}: {why}")),
        )
        .collect();
    // Every route added climbs from the task's highest refusal, and is given what the task has left
    // less what it keeps back.
    let refused = climb::refused(&course, pick.ladder);
    let left = TimeLeft {
        task_ms: pick.budget_ms,
        kept: pick.kept.as_ref(),
    };
    let input = Input {
        kinds: &kinds,
        seeds: pick.seeds,
        exits: pick.exits,
        learned: pick.learned,
        country: &pick.spec.country,
        limit: pick.limit,
        seed_limit: pick.seed_limit,
        course: &course,
        under_way: &[],
        refused: refused.as_ref(),
        lifetime_ms: pick.lifetime_ms,
        left,
    };
    // The routes left out for the time the task has left, and why.
    let left_out: Vec<String> = left_out
        .into_iter()
        .chain(conditions::out_of_time(&input))
        .collect();

    // The routes added, each with why.
    let mut added: Vec<(Chosen, For)> = Vec::new();
    // One route, with the running routes and those added under way.
    let one_more = |added: &[(Chosen, For)]| {
        let under_way: Vec<UnderWay> = running
            .iter()
            .map(|step| UnderWay::of(step))
            .chain(added.iter().map(|(r, _)| under_way(r)))
            .collect();
        let input = Input {
            under_way: &under_way,
            ..input
        };
        choice::choose(&input).ok()
    };
    if running.is_empty() {
        let chosen = match choice::choose(&input) {
            Ok(chosen) => chosen,
            Err(none) => {
                let (failure, why) = no_route_left(&none, &ended, &left_out, left);
                return Planned::Fail(failure, why);
            }
        };
        added.push((chosen, For::Choice));
    } else if left.route_ms() > 0 {
        let at_address = new_ends
            .iter()
            .filter(|e| ends::of(e.failure).at_its_address);
        for end in at_address {
            let chosen = one_more(&added);
            added.extend(chosen.map(|r| (r, For::Ended(end.step.id))));
        }
        let late_one = late
            .and_then(|id| running.iter().find(|s| s.id == id))
            .and_then(|s| Some((s.id, s.late_after_ms?)));
        if let Some((step, after_ms)) = late_one {
            let chosen = one_more(&added);
            added.extend(chosen.map(|r| (r, For::Late(step, after_ms))));
        }
    }

    let mut plan = planned.cloned().unwrap_or_else(|| {
        // How the task's country was chosen, then the site actions the task is given.
        let spec = pick.spec;
        let notes = std::iter::once(spec.country_chosen.note(&spec.country)).chain(
            pick.site_actions.iter().map(|given| {
                format!(
                    "the site actions {}: the request sent no actions, and its address matches \
                     their site; every route runs them",
                    given.id
                )
            }),
        );
        Plan {
            site: pick.site.clone(),
            steps: Vec::new(),
            heard: Vec::new(),
            late: None,
            planned_at_ms: pick.now_ms,
            notes: notes.collect(),
            site_actions: pick.site_actions.clone(),
        }
    });
    plan.heard.extend(new_ends.iter().map(|e| e.step.id));
    plan.late = plan.late.or(late);
    let from = plan.steps.len();
    let first = plan.steps.iter().map(|s| s.id + 1).max().unwrap_or(0);
    let inputs = build::Inputs {
        task_id: pick.spec.id,
        seeds: pick.seeds,
        work: pick.work,
        timeout_ms: left.route_ms(),
        timed: plan.late.is_none(),
    };
    for ((chosen, why), id) in added.iter().zip(first..) {
        plan.steps.push(build::step(chosen, id, &inputs));
        let mut note = match why {
            For::Choice => format!("step {id}: {}", chosen.why),
            For::Ended(ended) => format!("step {id}, in the place of step {ended}: {}", chosen.why),
            For::Late(late, after_ms) => format!(
                "step {id}, beside step {late}, late: no document {after_ms} ms after its scraper took it; {}",
                chosen.why
            ),
        };
        if let Some(elsewhere) = elsewhere(chosen, &pick.spec.country) {
            note = format!("{note}; {elsewhere}");
        }
        if let Some(given) = left.given() {
            note = format!("{note}; {given}");
        }
        tracing::debug!(origin = %pick.site.origin, "{note}");
        plan.notes.push(note);
    }
    for note in left_out {
        if !plan.notes.contains(&note) {
            plan.notes.push(note);
        }
    }
    // No route added carries a session though the site has some.
    if !added.is_empty()
        && !added.iter().any(|(r, _)| r.route.session().is_some())
        && let Some(note) = pick.sessions_left_out
        && !plan.notes.contains(&note)
    {
        plan.notes.push(note);
    }
    Planned::Write { plan, from }
}

/// What a route says when the task asked for a country it does not go out in, the session of
/// another country it lends among it.
fn elsewhere(chosen: &Chosen, asked: &str) -> Option<String> {
    let country = match &chosen.exit {
        Some(Exit::Seed(seed)) => seed.country(),
        Some(Exit::Kept(binding)) => binding.proxy.country(),
        None => None,
    };
    if country.is_some_and(|c| c.eq_ignore_ascii_case(asked)) {
        return None;
    }
    let there = match (&chosen.exit, country) {
        (None, _) => "directly".to_string(),
        (Some(_), Some(country)) => format!("in {country}"),
        (Some(_), None) => "in a country not known".to_string(),
    };
    let what = match chosen.route.session() {
        Some(session) => format!(
            "it lends session {}, which goes out {there}",
            session.storage_key
        ),
        None => format!("it goes out {there}"),
    };
    Some(format!(
        "{what}, not in {asked} as the task asked: no route the task may take goes out there"
    ))
}

/// Why a route is added.
enum For {
    /// The choice, with nothing of the task running.
    Choice,
    /// In the place of this step, which ended at its address.
    Ended(StepId),
    /// Beside this step, which had no document this long after its scraper took it.
    Late(StepId, u64),
}

/// No exit can carry any kind, and nothing of the task runs.
fn no_exit(unrouted: &[String]) -> Failure {
    Failure::new(
        FailureReason::Unavailable,
        format!("no exit can carry the task: {}", unrouted.join("; ")),
    )
}

/// No route is left and nothing of the task runs (`none`, why).
fn no_route_left(
    none: &NoRoute,
    ended: &[Ended<'_>],
    left_out: &[String],
    left: TimeLeft<'_>,
) -> (Failure, TaskEnd) {
    let why = match none {
        NoRoute::Refused(kind) => TaskEnd::Refused {
            scraper: kind.clone(),
        },
        NoRoute::Left => TaskEnd::NoRoute,
        NoRoute::OutOfTime => TaskEnd::OutOfTime,
    };
    let failure = no_route_failure(none, ended, left_out, left);
    (failure, why)
}

fn no_route_failure(
    none: &NoRoute,
    ended: &[Ended<'_>],
    left_out: &[String],
    left: TimeLeft<'_>,
) -> Failure {
    let out_of_time = format!("no route can be done in the {left}");
    match ended.last() {
        Some(end) => {
            let message = match none {
                NoRoute::Refused(kind) => format!(
                    "no route is left: the site refused {kind}, the highest kind on the ladder \
                     serving the request, through every exit it may go out through: {}",
                    end.failure.message
                ),
                NoRoute::Left => format!("no route is left: {}", end.failure.message),
                NoRoute::OutOfTime => format!("{out_of_time}: {}", end.failure.message),
            };
            Failure {
                message,
                ..end.failure.clone()
            }
        }
        None => match (none, left_out) {
            (NoRoute::OutOfTime, []) => {
                Failure::new(FailureReason::Timeout, out_of_time).waiting_on(WaitedOn::Planner)
            }
            (NoRoute::OutOfTime, _) => Failure::new(
                FailureReason::Timeout,
                format!("{out_of_time}: {}", left_out.join("; ")),
            )
            .waiting_on(WaitedOn::Planner),
            (_, []) => Failure::internal("no route is left: the route choice gave the task none"),
            _ => Failure::new(
                FailureReason::Unavailable,
                format!("no usable exit: {}", left_out.join("; ")),
            ),
        },
    }
}

/// A route added, as a running route of the task it is under way.
fn under_way(chosen: &Chosen) -> UnderWay {
    UnderWay {
        scraper: chosen.scraper.clone(),
        exit: chosen.exit.as_ref().map(|exit| match exit {
            Exit::Seed(seed) => seed.id().to_string(),
            Exit::Kept(binding) => binding.proxy.id.clone(),
        }),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/planning/pick/mod.rs"]
mod tests;
