//! What a planner's pick of a task comes to, from what was gathered ([`super::PlanningService`]),
//! each chosen route turned into the step that sets it ([`step`]), bound to its seed there.

use std::sync::Arc;

use nr_shared::learning::Learned;
use nr_shared::model::{
    Country, EngineClass, Failure, FailureReason, GroupKey, Plan, ProxyRef, Route as StepRoute,
    ScraperKind, ServedFrom, SiteActions, SiteKeys, Step, StepId, TaskEnd, TaskSpec, WaitedOn,
};
use nr_shared::producer::Assignment;
use nr_shared::proxy_pool::choice::{Exits, ProxyCandidate, ProxyPool};
use nr_shared::registry::Ladder;
use nr_shared::sessions::PooledSession;
use nr_shared::stores::BusError;
use nr_shared::tasks::TaskSnapshot;
use nr_shared::tasks::ends;

use super::Planned;
use crate::services::choice::course::{self, Course, Ended, UnderWay};
use crate::services::choice::time::{Kept, TimeLeft};
use crate::services::choice::{
    self, Cached, Chosen, Exit, Input, Kind, NoRoute, conditions, routes,
};

/// The session the pool lends a kind, but those of the given storage keys.
pub(super) type Lend<'a> =
    dyn Fn(&ScraperKind, EngineClass, bool, &[String]) -> Option<Arc<PooledSession>> + Sync + 'a;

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
    /// The proxy pool, which binds each step added to its seed ([`ProxyPool::bind`]).
    pub proxies: &'a ProxyPool,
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
    pub work: &'a [(ScraperKind, Assignment, bool)],
    pub now_ms: u64,
    /// What the task has left (ms).
    pub budget_ms: u64,
    /// What the task keeps back of it for the parse its formats need (`super::parses`).
    pub kept: Option<Kept>,
    /// The stored page that serves the task, found as it was first planned (`super::stored`).
    pub cached: Option<Cached>,
}

/// What `pick` comes to.
///
/// # Errors
/// [`BusError`] when a step added cannot be bound to its seed: a rotating seed's site token could
/// not be taken.
pub(super) async fn planned(pick: Pick<'_>) -> Result<Planned, BusError> {
    let planned = pick.task.and_then(|t| t.plan.as_ref());
    let ended = pick.task.map_or_default(course::ended);
    let running = pick.task.map_or_default(course::running);
    // The exit groups serving the site, which the same status must come through before it is the
    // site's own reply ([`ends::own_answer`]). A rotating seed is one group, as any seed, whatever
    // tokens it shows the site (2026-12-08).
    let mut groups: Vec<GroupKey> = pick.seeds.iter().map(ProxyCandidate::group_key).collect();
    groups.sort_unstable();
    groups.dedup();
    let course = Course::of(&ended, groups.len().max(1));
    if let Some(failure) = course.ends.clone() {
        return Ok(Planned::Fail(failure, TaskEnd::OwnAnswer));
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
        return Ok(Planned::Deadline);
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
    // Every route of the kinds, reckoned once for the pick.
    let cached = pick.cached.as_ref();
    let all = routes::all(&kinds, pick.seeds, pick.exits, pick.learned);
    // The kinds no exit can carry, and why.
    let unrouted: Vec<String> = kinds
        .iter()
        .filter_map(|kind| {
            let why = routes::unrouted(kind, &all, pick.exits)?;
            Some(format!("{}: {why}", kind.scraper))
        })
        .collect();
    // The cached route goes out through no exit.
    let cached_open = cached.is_some() && !course.cached_gone;
    if running.is_empty() && unrouted.len() == kinds.len() && !cached_open {
        return Ok(Planned::Fail(no_exit(&unrouted), TaskEnd::NoRoute));
    }
    // The exits heavy routes may not go out through, those no route may go out through by their
    // marks, and why.
    let unplaced = conditions::exits_where(&all, |route| {
        conditions::unplaced(route.class(), route.exit, pick.exits)
    });
    let marked = conditions::exits_where(&all, |route| {
        route
            .exit
            .and_then(|exit| conditions::marked(exit, &course))
    });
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
    let refused = course::refused(&course, pick.ladder);
    let left = TimeLeft {
        task_ms: pick.budget_ms,
        kept: pick.kept.as_ref(),
    };
    let input = Input {
        kinds: &kinds,
        exits: pick.exits,
        learned: pick.learned,
        country: pick.spec.country,
        limit: pick.limit,
        seed_limit: pick.seed_limit,
        course: &course,
        under_way: &[],
        refused: refused.as_ref(),
        lifetime_ms: pick.lifetime_ms,
        left,
        beside_late: None,
        cached,
    };
    // The routes left out for the time the task has left, and why.
    let left_out: Vec<String> = left_out
        .into_iter()
        .chain(conditions::out_of_time(&input, &all))
        .collect();

    // The routes added, each with why.
    let mut added: Vec<(Chosen, For)> = Vec::new();
    // One route, with the running routes and those added under way.
    let one_more = |added: &[(Chosen, For)], beside_late: Option<&GroupKey>| {
        let under_way: Vec<UnderWay> = running
            .iter()
            .map(|step| UnderWay::of(step))
            .chain(added.iter().map(|(r, _)| under_way(r)))
            .collect();
        let input = Input {
            under_way: &under_way,
            beside_late,
            ..input
        };
        choice::choose(&input, &all).ok()
    };
    if running.is_empty() {
        let chosen = match choice::choose(&input, &all) {
            Ok(chosen) => chosen,
            Err(none) => {
                let (failure, why) = no_route_left(&none, &ended, &left_out, left);
                return Ok(Planned::Fail(failure, why));
            }
        };
        added.push((chosen, For::Choice));
    } else if left.route_ms() > 0 {
        let at_address = new_ends
            .iter()
            .filter(|e| ends::of(e.failure).at_its_address);
        for end in at_address {
            let chosen = one_more(&added, None);
            added.extend(chosen.map(|r| (r, For::Ended(end.step.id))));
        }
        let late_one = late
            .and_then(|id| running.iter().find(|s| s.id == id))
            .and_then(|s| Some((s.id, late_by(s)?, s.proxy.as_ref().map(ProxyRef::group_key))));
        if let Some((step, by, group)) = late_one {
            let chosen = one_more(&added, group.as_ref());
            added.extend(chosen.map(|r| (r, For::Late(step, by))));
        }
    }

    let mut plan = planned.cloned().unwrap_or_else(|| {
        // How the task's country was chosen, then the site actions the task is given.
        let spec = pick.spec;
        let notes = std::iter::once(spec.country_chosen.note(spec.country)).chain(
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
    let inputs = Inputs {
        proxies: pick.proxies,
        origin: &pick.site.origin,
        seeds: pick.seeds,
        work: pick.work,
        timeout_ms: left.route_ms(),
        timed: plan.late.is_none(),
        now_ms: pick.now_ms,
    };
    for ((chosen, why), id) in added.iter().zip(first..) {
        plan.steps.push(step(chosen, id, &inputs).await?);
        let mut note = match why {
            For::Choice => format!("step {id}: {}", chosen.why),
            For::Ended(ended) => format!("step {id}, in the place of step {ended}: {}", chosen.why),
            For::Late(late, by) => {
                format!("step {id}, beside step {late}, late: {by}; {}", chosen.why)
            }
        };
        // The cached route goes out nowhere and is given no time: its note says the page it takes.
        if let StepRoute::Cached { step } = &chosen.route {
            note = format!("{note}; {}", served(step, pick.now_ms));
        } else {
            if let Some(elsewhere) = elsewhere(chosen, pick.spec.country) {
                note = format!("{note}; {elsewhere}");
            }
            if let Some(given) = left.given() {
                note = format!("{note}; {given}");
            }
        }
        tracing::debug!(origin = %pick.site.origin, "{note}");
        plan.notes.push(note);
    }
    for note in left_out {
        if !plan.notes.contains(&note) {
            plan.notes.push(note);
        }
    }
    // No route added carries a session though the site has some (the cached route goes to no site).
    let to_site = added
        .iter()
        .any(|(r, _)| !matches!(r.route, StepRoute::Cached { .. }));
    if to_site
        && !added.iter().any(|(r, _)| r.route.session().is_some())
        && let Some(note) = pick.sessions_left_out
        && !plan.notes.contains(&note)
    {
        plan.notes.push(note);
    }
    // The page the cached route takes, when it is among those added: the planner runs it.
    let runs_cached = added
        .iter()
        .any(|(r, _)| matches!(r.route, StepRoute::Cached { .. }));
    let stored = pick
        .cached
        .filter(|_| runs_cached)
        .map(|cached| Box::new(cached.page));
    Ok(Planned::Write { plan, from, stored })
}

/// What a cached route's note says of the page it takes, at `now_ms`.
fn served(step: &ServedFrom, now_ms: u64) -> String {
    format!(
        "served from the page step {} of task {} fetched {} ms ago",
        step.step_id,
        step.task_id,
        now_ms.saturating_sub(step.fetched_at_ms)
    )
}

/// What a route says when the task asked for a country it does not go out in, the session of
/// another country it lends among it.
fn elsewhere(chosen: &Chosen, asked: Country) -> Option<String> {
    let country = match &chosen.exit {
        Some(Exit::Seed(seed)) => seed.country(),
        Some(Exit::Kept(kept)) => kept.country(),
        None => None,
    };
    if country == Some(asked) {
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
    /// Beside this step, late by its bounds, in words ([`late_by`]).
    Late(StepId, String),
}

/// The bounds `step` was late by, in words; none for a step never late. Its scraper tells it late by
/// whichever passed first, which the planner is not told.
fn late_by(step: &Step) -> Option<String> {
    let document = step
        .late_after_ms
        .map(|ms| format!("its document not whole and parsed {ms} ms after its scraper took it"));
    let exit = step
        .exit_late_after_ms
        .map(|ms| format!("its way through its exit not open {ms} ms after it was asked"));
    match (document, exit) {
        (Some(document), Some(exit)) => Some(format!("{document}, or {exit}")),
        (one, other) => one.or(other),
    }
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
            Exit::Kept(kept) => kept.id.clone(),
        }),
    }
}

pub(super) struct Inputs<'a> {
    /// The proxy pool, which binds a step to its seed.
    pub proxies: &'a ProxyPool,
    /// The site's origin, one of whose tokens a rotating seed's step takes.
    pub origin: &'a str,
    pub seeds: &'a [ProxyCandidate],
    /// Who makes each requested format on each candidate kind
    /// ([`nr_shared::producer::matching::assign`]), and whether its step hands its parses the
    /// style sheets its page links to ([`nr_shared::producer::matching::reads_looks`]).
    pub work: &'a [(ScraperKind, Assignment, bool)],
    /// The time each step is given.
    pub timeout_ms: u64,
    /// A step may be late ([`Chosen::late_after_ms`], [`Chosen::exit_late_after_ms`]).
    pub timed: bool,
    /// When the steps are set (unix ms).
    pub now_ms: u64,
}

/// The step `id` that sets `chosen`. A route through a seed is bound to it for as long as the step
/// is given ([`ProxyPool::bind`]: a rotating seed's through a site's token); a kept exit goes out
/// as it was kept, its token's with it.
///
/// # Errors
/// [`BusError`] when a rotating seed's site token cannot be taken.
pub(super) async fn step(
    chosen: &Chosen,
    id: StepId,
    inputs: &Inputs<'_>,
) -> Result<Step, BusError> {
    let (work, sheets) = inputs
        .work
        .iter()
        .find(|(kind, _, _)| *kind == chosen.scraper)
        .map_or_default(|(_, work, sheets)| (work.clone(), *sheets));
    // The cached route is given no time: the planner ends its step at once.
    let timeout_ms = match chosen.route {
        StepRoute::Cached { .. } => 0,
        StepRoute::New | StepRoute::Session(_) | StepRoute::Warm { .. } => inputs.timeout_ms,
    };
    let proxy = match &chosen.exit {
        Some(Exit::Seed(seed)) => {
            let until = inputs.now_ms.saturating_add(timeout_ms);
            let bound = inputs
                .proxies
                .bind(seed, inputs.origin, until, &[], inputs.now_ms);
            Some(bound.await?)
        }
        Some(Exit::Kept(kept)) => Some(as_now(kept.clone(), inputs.seeds)),
        None => None,
    };
    Ok(Step {
        id,
        scraper: chosen.scraper.clone(),
        class: chosen.class,
        proxy,
        route: chosen.route.clone(),
        capture_session: chosen.capture_session,
        timeout_ms,
        late_after_ms: chosen.late_after_ms.filter(|_| inputs.timed),
        exit_late_after_ms: chosen.exit_late_after_ms.filter(|_| inputs.timed),
        offered_at_ms: 0,
        work,
        sheets,
    })
}

/// The kept exit `proxy` through its address and its site token, as its seed is now.
fn as_now(proxy: ProxyRef, seeds: &[ProxyCandidate]) -> ProxyRef {
    match seeds.iter().find(|c| c.id() == proxy.id) {
        Some(seed) => seed.state.exit_through(proxy.url, proxy.token),
        None => proxy,
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/planning/pick/mod.rs"]
mod tests;
