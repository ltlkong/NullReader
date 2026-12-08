//! The route choice: everything learned about a site, reckoned in one place. Pure.
//!
//! A route is a scraper kind in a state (new visitor, with a session, on a warm page) through an exit.
//! A pick reckons every route once ([`routes::all`]); [`choose`] starts one of them: all routes,
//! minus hard conditions, then the climb after a refusal, minus routes too long for the time left,
//! narrowed by the preferences, ordered by the ranks. Before them all, the page an earlier task
//! stored that serves the task ([`Cached`]), while it was not found gone: no condition, preference,
//! climb or rank reads it, since it goes out through no exit and is given no time (cache.md).

pub(crate) mod conditions;
pub(crate) mod course;
mod ranks;
pub(crate) mod routes;
/// Made-up kinds, seeds, learned rows and pooled sessions for the planner's tests.
#[cfg(test)]
#[path = "../../../tests/support/services/choice/mod.rs"]
pub(crate) mod sample;
pub(crate) mod time;

use std::sync::Arc;

use nr_shared::learning::{Learned, State};
use nr_shared::model::{Country, EngineClass, GroupKey, ProxyRef, Route as StepRoute, ScraperKind};
use nr_shared::proxy_pool::choice::{Exits, ProxyCandidate};
use nr_shared::registry::WarmPage;
use nr_shared::sessions::PooledSession;
use nr_shared::tasks::cache::StoredPage;

use self::course::{Course, Refused, UnderWay};
use self::routes::{Route, Through};
use self::time::TimeLeft;

/// A kind that serves the request, with what it could carry.
#[derive(Debug, Clone)]
pub(crate) struct Kind {
    /// The kind, as it registered.
    pub scraper: ScraperKind,
    /// Its class, light or heavy.
    pub class: EngineClass,
    /// Its declaration takes a proxy: it may go out through a seed other than the local one.
    pub accepts_proxy: bool,
    /// Its declaration takes a session: it may carry one of the pool's.
    pub accepts_session: bool,
    /// The session of the site the pool lends this kind
    /// ([`nr_shared::sessions::Picked::for_step`]).
    pub session: Option<Arc<PooledSession>>,
    /// The warm state an instance of the kind holds on the origin.
    pub warm: Option<WarmPage>,
    /// Its place on the ladder (`planner.ladder`), the foot 0: its score.
    pub rung: usize,
    /// It has no free place: its registered capacity taken and steps of it waiting. The ladder is
    /// soft: it goes after the kinds with one.
    pub full: bool,
}

/// The page an earlier task's step stored that serves a task, found once as the task is taken
/// (`planning`): the cached route.
#[derive(Debug, Clone)]
pub(crate) struct Cached {
    /// The kind of the step that fetched it, which the route's step names.
    pub scraper: ScraperKind,
    /// That kind's class.
    pub class: EngineClass,
    /// The page, as its task's row holds it.
    pub page: StoredPage,
}

impl Cached {
    /// The cached route, chosen: its kind's step through no exit, capturing nothing, never late.
    fn chosen(&self) -> Chosen {
        Chosen {
            scraper: self.scraper.clone(),
            class: self.class,
            route: StepRoute::Cached {
                step: self.page.from,
            },
            exit: None,
            capture_session: false,
            late_after_ms: None,
            exit_late_after_ms: None,
            why: "a page an earlier task stored, before every route that fetches it".into(),
        }
    }
}

/// What the choice is made from; it reads nothing else.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Input<'a> {
    /// The kinds that serve the request (`planner.ladder` lists them).
    pub kinds: &'a [Kind],
    /// Where the site may be reached from.
    pub exits: Exits,
    /// What was learned of the site in the country the task asked for.
    pub learned: &'a Learned,
    /// The country the task asked to come out in.
    pub country: Country,
    /// `proxies.site_limit`.
    pub limit: u64,
    /// `proxies.seed_limit`.
    pub seed_limit: u64,
    /// What the task's ended routes showed.
    pub course: &'a Course,
    /// The task's routes still running.
    pub under_way: &'a [UnderWay],
    /// The highest new visitor or warm route the site refused on the task (`course::refused`), when
    /// it refused one.
    pub refused: Option<&'a Refused>,
    /// The lifetime measured for the site's sessions (0: they are not reusable), while it is known.
    pub lifetime_ms: Option<u64>,
    /// The time a route is given: what the task has left less what it keeps back for its parse
    /// (`time`).
    pub left: TimeLeft<'a>,
    /// The exit group of the late route the route is added beside, when it went out through a seed.
    pub beside_late: Option<&'a GroupKey>,
    /// The stored page that serves the task, when one was found as it was taken.
    pub cached: Option<&'a Cached>,
}

/// The exit a chosen route goes out through.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Exit {
    /// A seed, bound for the step when it is set ([`nr_shared::proxy_pool::choice::ProxyPool::bind`]).
    Seed(ProxyCandidate),
    /// The exit a session was captured through, or a warm state was left on.
    Kept(ProxyRef),
}

/// A route chosen, as its step makes it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Chosen {
    /// The kind that runs the step.
    pub scraper: ScraperKind,
    /// The kind's class, light or heavy.
    pub class: EngineClass,
    /// What the scraper is to the site, with what it carries.
    pub route: StepRoute,
    /// None: directly.
    pub exit: Option<Exit>,
    /// `Step::capture_session`.
    pub capture_session: bool,
    /// `Step::late_after_ms` ([`routes::late_after_ms`]).
    pub late_after_ms: Option<u64>,
    /// `Step::exit_late_after_ms` ([`routes::exit_late_after_ms`]).
    pub exit_late_after_ms: Option<u64>,
    /// Why the route is there, as `Plan::notes` says it.
    pub why: String,
}

/// Why no route is chosen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoRoute {
    /// The hard conditions leave none.
    Left,
    /// The site refused this kind, the highest kind on the ladder serving the request, through
    /// every exit it may go out through (`climb`).
    Refused(ScraperKind),
    /// Every route the other conditions leave (and the climb takes) is expected to take longer than
    /// the time a route is given (`conditions::too_long`), or what the task keeps back for its
    /// parse leaves it none.
    OutOfTime,
}

/// The route to start of `all`, the routes of `input` ([`routes::all`]): the best by the climb, the
/// preferences and the ranks.
pub(crate) fn choose(input: &Input<'_>, all: &[Route<'_>]) -> Result<Chosen, NoRoute> {
    if let Some(cached) = input.cached
        && !input.course.cached_gone
    {
        return Ok(cached.chosen());
    }
    let possible: Vec<&Route<'_>> = all
        .iter()
        .filter(|r| !conditions::excluded(r, input))
        .collect();
    // None is left, whatever the site refused.
    if possible.is_empty() {
        return Err(NoRoute::Left);
    }
    // The site refused to the end, whatever time the task has left.
    if let Some(refused) = input.refused
        && course::climb(&possible, refused, input.course).is_none()
    {
        return Err(NoRoute::Refused(refused.scraper.clone()));
    }
    // Those that can be done in the time a route is given.
    let given_ms = input.left.route_ms();
    let free: Vec<&Route<'_>> = possible
        .into_iter()
        .filter(|r| given_ms > 0 && conditions::too_long(r, given_ms).is_none())
        .collect();
    if free.is_empty() {
        return Err(NoRoute::OutOfTime);
    }
    let climbed = match input.refused {
        Some(refused) => {
            Some(course::climb(&free, refused, input.course).ok_or(NoRoute::OutOfTime)?)
        }
        None => None,
    };
    let free = match &climbed {
        Some(climbed) => free
            .into_iter()
            .filter(|r| climbed.takes(r, input.course))
            .collect(),
        None => free,
    };
    let left = conditions::narrowed(free, input);
    let seen = ranks::site_seen(input.learned, input.kinds);
    let best = left
        .into_iter()
        .min_by(|a, b| ranks::order(a, b, seen))
        .ok_or(NoRoute::Left)?;
    let expectation = ranks::expectation(best);
    let why = match (&climbed, input.refused) {
        (Some(climbed), Some(refused)) => climbed.because(refused, &expectation),
        _ => ranks::because(best, seen, &expectation),
    };
    Ok(chosen(best, why, input))
}

fn chosen(route: &Route<'_>, why: String, input: &Input<'_>) -> Chosen {
    let kind = route.kind;
    let step_route = match (route.state, &kind.session, &kind.warm) {
        (State::Session, Some(session), _) => StepRoute::Session(session.session.clone()),
        (State::Warm, _, Some(warm)) => StepRoute::Warm {
            instance: warm.instance.clone(),
        },
        _ => StepRoute::New,
    };
    let exit = route.exit.map(|e| match e {
        Through::Seed(seed) => Exit::Seed(seed.clone()),
        Through::Kept(binding, _) => Exit::Kept(binding.clone()),
    });
    Chosen {
        scraper: kind.scraper.clone(),
        class: kind.class,
        capture_session: captures(kind, &step_route, input.lifetime_ms),
        route: step_route,
        exit,
        late_after_ms: routes::late_after_ms(route),
        exit_late_after_ms: routes::exit_late_after_ms(route),
        why,
    }
}

/// Whether a step of `kind` on `route` captures a session for the pool, decided here once
/// ([`nr_shared::model::Step::capture_session`]).
pub(crate) fn captures(kind: &Kind, route: &StepRoute, lifetime_ms: Option<u64>) -> bool {
    kind.class == EngineClass::Heavy
        && kind.accepts_session
        && route.session().is_none()
        && lifetime_ms != Some(0)
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/mod.rs"]
mod tests;
