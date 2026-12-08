//! Every route a request may take, what the learned rows say of each, and when it is late. Pure.
//!
//! What the learned rows say of a route is the shared measure's one reckoning
//! ([`measure::route`], the earning service's too): its kind in its state on the site
//! ([`measure::Visitor`]), its exit's node from its kind's, the door a new visitor through a seed
//! meets, its times in its state at its exit's pace and its expected time.
//!
//! A route is late when its document has not come whole and been parsed [`LATE_MULTIPLE`] times
//! its kind's time to its document after the scraper took it. A route nothing tells that time of is
//! never late by it. It is late at its exit sooner, when its way through its exit is not open
//! [`LATE_MULTIPLE`] times its exit's usual time to open one after it was asked (owner,
//! 2026-12-08). The scraper hands the task back once and the planner adds one route beside it; the
//! added route cannot trigger another.

use nr_shared::learning::measure::{self, Scope};
use nr_shared::learning::{Counts, Learned, State};
use nr_shared::model::{EngineClass, GroupKey, ProxyKind, ProxyRef};
use nr_shared::proxy_pool::choice::{Exits, ProxyCandidate};

use super::Kind;
use super::conditions;

/// The exit a route goes out through.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Through<'a> {
    /// A seed, for a new visitor.
    Seed(&'a ProxyCandidate),
    /// The exit a session was captured through or a warm state was left on, with its seed as it is
    /// now.
    Kept(&'a ProxyRef, Option<&'a ProxyCandidate>),
}

impl<'a> Through<'a> {
    /// The seed's id.
    pub(crate) fn id(&self) -> &'a str {
        match self {
            Through::Seed(c) => c.id(),
            Through::Kept(b, _) => &b.id,
        }
    }

    /// The seed as a candidate now.
    pub(crate) fn seed(&self) -> Option<&'a ProxyCandidate> {
        match self {
            Through::Seed(c) => Some(c),
            Through::Kept(_, c) => *c,
        }
    }

    /// The group its seed is counted and left out with.
    pub(crate) fn group_key(&self) -> GroupKey {
        match self {
            Through::Seed(c) => c.group_key(),
            Through::Kept(b, _) => b.group_key(),
        }
    }

    /// What it costs ([`ProxyKind::cost`]).
    pub(crate) fn cost(&self) -> u8 {
        match self {
            Through::Seed(c) => c.cost(),
            Through::Kept(b, _) => b.kind.cost(),
        }
    }

    /// Its pace by its seed's speed ([`ProxyCandidate::pace`]); a seed not among the candidates
    /// now is at the median (1).
    pub(crate) fn pace(&self) -> f64 {
        self.seed().map_or(1.0, |c| c.pace)
    }
}

/// A route, with what the learned rows say of it.
#[derive(Debug, Clone)]
pub(crate) struct Route<'a> {
    pub kind: &'a Kind,
    pub state: State,
    pub exit: Option<Through<'a>>,
    /// The row of its kind in its state, and the scope it was read at.
    pub own: Option<(Counts, Scope)>,
    /// Its chance to be let in, by the learned rows: its door's times its exit's node, which starts
    /// from its kind's ([`measure::route`]).
    pub chance: f64,
    /// The seed's door a new visitor through a seed meets on the site: its chance and its time to
    /// turn the address away ([`measure::seed_door`]).
    pub door: Option<measure::Door>,
    /// Its exit's pace: its speed over the median of the healthy seeds' (1: directly, or a speed
    /// not measured).
    pub pace: f64,
    /// The time its document is expected to take to come whole and be parsed: its kind's in its
    /// state at its exit's pace; none when nothing tells one.
    pub document_ms: Option<f64>,
    /// Its own usual time to a page ready at its exit's pace: its kind in its state's on the site;
    /// none before a page of it was whole there.
    pub usual_ms: Option<f64>,
    /// Its usual time, else its kind's in its state at its exit's pace ([`measure::route_times`]).
    pub taken_ms: Option<f64>,
    /// Its time to a failed end at its exit's pace: its own, else its kind's (2026-12-08).
    pub failed_ms: Option<f64>,
    /// Its expected time to a whole page, its failures' cost counted ([`measure::expected`]).
    pub expected: f64,
}

impl<'a> Route<'a> {
    pub(crate) fn class(&self) -> EngineClass {
        self.kind.class
    }

    /// The seed it goes out through, as a candidate now.
    pub(crate) fn seed(&self) -> Option<&'a ProxyCandidate> {
        self.exit.and_then(|e| e.seed())
    }

    /// Its exit's id; none directly.
    pub(crate) fn exit_id(&self) -> Option<&'a str> {
        self.exit.map(|e| e.id())
    }

    /// Its kind in its state was judged on the site itself (the template or the site).
    fn judged_here(&self) -> Option<&Counts> {
        self.own
            .as_ref()
            .filter(|(_, scope)| scope.here())
            .map(|(c, _)| c)
    }

    /// Its kind in its state failed on the site.
    pub(crate) fn failed_here(&self) -> bool {
        self.judged_here().is_some_and(failed)
    }

    /// A light kind with no failure on the site.
    pub(crate) fn light_first(&self) -> bool {
        self.class() == EngineClass::Light && !self.failed_here()
    }
}

/// The seeds a new visitor of `kind` may go out through.
pub(crate) fn seeds_for<'a>(kind: &Kind, seeds: &'a [ProxyCandidate]) -> Vec<&'a ProxyCandidate> {
    seeds
        .iter()
        .filter(|s| kind.accepts_proxy || s.kind() == ProxyKind::Local)
        .collect()
}

/// The states and exits `kind` may take to a site of `exits` over `seeds`.
pub(crate) fn ways<'a>(
    kind: &'a Kind,
    seeds: &'a [ProxyCandidate],
    exits: Exits,
) -> Vec<(State, Option<Through<'a>>)> {
    let allowed = seeds_for(kind, seeds);
    let mut ways = Vec::new();
    if allowed.is_empty() && exits == Exits::Direct {
        ways.push((State::New, None));
    }
    ways.extend(
        allowed
            .into_iter()
            .map(|seed| (State::New, Some(Through::Seed(seed)))),
    );
    let kept = |b: &'a ProxyRef| Through::Kept(b, seeds.iter().find(|s| s.id() == b.id));
    if let Some(session) = &kind.session {
        ways.push((State::Session, Some(kept(&session.exit))));
    }
    if let Some(warm) = &kind.warm {
        ways.push((State::Warm, warm.key.exit.as_ref().map(kept)));
    }
    ways
}

/// Why `kind` has no route among `all`, the routes to a site of `exits` ([`all`]).
pub(crate) fn unrouted(kind: &Kind, all: &[Route<'_>], exits: Exits) -> Option<String> {
    let ways: Vec<&Route<'_>> = all
        .iter()
        .filter(|route| route.kind.scraper == kind.scraper)
        .collect();
    if ways
        .iter()
        .any(|route| conditions::unplaced(kind.class, route.exit, exits).is_none())
    {
        return None;
    }
    Some(match exits {
        _ if !ways.is_empty() => "no exit it may use has a known place".to_string(),
        Exits::Proxies => "proxies.use_local is false, so it must go through a proxy seed, \
                           and no proxy seed is usable"
            .to_string(),
        _ if kind.accepts_proxy => "no seed is usable, not even local".to_string(),
        _ => "it takes no proxy, and the local seed is not usable".to_string(),
    })
}

/// Every route of `kinds` over `seeds` to a site of `exits`, reckoned from `learned`, each kind's
/// in its order.
pub(crate) fn all<'a>(
    kinds: &'a [Kind],
    seeds: &'a [ProxyCandidate],
    exits: Exits,
    learned: &Learned,
) -> Vec<Route<'a>> {
    let mut routes = Vec::new();
    for kind in kinds {
        // What the learned rows say of the kind in each of its states, the same through every exit.
        let mut visitors: Vec<measure::Visitor<'_>> = Vec::new();
        for (state, exit) in ways(kind, seeds, exits) {
            let known = visitors.iter().find(|visitor| visitor.state == state).copied();
            let visitor = known.unwrap_or_else(|| {
                let visitor = measure::Visitor::of(learned, &kind.scraper, state);
                visitors.push(visitor);
                visitor
            });
            routes.push(reckon(kind, &visitor, exit, learned));
        }
    }
    routes
}

/// The route of `kind` as `visitor` through `exit`, by `learned` ([`measure::route`]).
fn reckon<'a>(
    kind: &'a Kind,
    visitor: &measure::Visitor<'_>,
    exit: Option<Through<'a>>,
    learned: &Learned,
) -> Route<'a> {
    let group = exit.map(|e| e.group_key());
    let pace = exit.map_or(1.0, |e| e.pace());
    let reckoned = measure::route(
        learned,
        visitor,
        exit.zip(group.as_ref()).map(|(e, group)| measure::Exit {
            seed: e.id(),
            group,
            pace,
        }),
    );
    Route {
        kind,
        state: visitor.state,
        exit,
        own: visitor.own,
        chance: reckoned.chance,
        door: reckoned.door,
        pace,
        document_ms: reckoned.times.document_ms,
        usual_ms: reckoned.times.own_ms,
        taken_ms: reckoned.times.taken_ms,
        failed_ms: reckoned.times.failed_ms,
        expected: reckoned.expected,
    }
}

/// Whether a row counts a failure.
pub(super) fn failed(c: &Counts) -> bool {
    c.refused > 0.0 || c.collected > c.whole
}

/// How many times its expected time a route's document may take before it is late.
pub(super) const LATE_MULTIPLE: f64 = 3.0;

/// The minimum lateness wait, ms, of either bound: 3x a small usual time is within normal variation.
pub(super) const LATE_LEAST_MS: f64 = 2_000.0;

/// How long after its scraper took it `route` is late, its document not whole and parsed (owner,
/// 2026-12-08): by its kind's time to its document; none for a route nothing tells that time of.
pub(super) fn late_after_ms(route: &Route<'_>) -> Option<u64> {
    route.document_ms.map(late_after)
}

/// How long after its way through its exit was first asked `route` is late at its exit, its way not
/// open (owner, 2026-12-08): by its exit's usual time to open one, the proxy upkeep's measure of a
/// small reply through it ([`nr_shared::proxy_pool::ProxyState::speed_ms`]). None directly, through
/// the local seed (no proxy opens a way), or through a seed whose time is not measured.
pub(super) fn exit_late_after_ms(route: &Route<'_>) -> Option<u64> {
    let seed = route
        .seed()
        .filter(|seed| seed.kind() != ProxyKind::Local)?;
    let usual = seed.state.speed_ms?;
    Some(late_after(usual as f64))
}

/// [`LATE_MULTIPLE`] times `usual_ms`, [`LATE_LEAST_MS`] at least.
fn late_after(usual_ms: f64) -> u64 {
    (LATE_MULTIPLE * usual_ms).max(LATE_LEAST_MS).round() as u64
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/routes.rs"]
mod tests;
