//! Every route a request may take, and what the learned rows say of each.

use nr_shared::learning::measure::{self, Scope};
use nr_shared::learning::{Counts, Learned, Row, State};
use nr_shared::model::{EngineClass, ExitBinding, GroupKey, ProxyKind, ScraperKind};
use nr_shared::proxy_pool::choice::{Exits, ProxyCandidate};

use super::Kind;
use super::conditions;
use super::learned;

/// The exit a route goes out through.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Through<'a> {
    /// A seed, for a new visitor.
    Seed(&'a ProxyCandidate),
    /// The exit a session was captured through or a warm state was left on, with its seed as it is
    /// now.
    Kept(&'a ExitBinding, Option<&'a ProxyCandidate>),
}

impl<'a> Through<'a> {
    /// The seed's id.
    pub(crate) fn id(&self) -> &'a str {
        match self {
            Through::Seed(c) => c.id(),
            Through::Kept(b, _) => &b.proxy.id,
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
            Through::Kept(b, _) => b.proxy.group_key(),
        }
    }

    /// What it costs ([`ProxyKind::cost`]).
    pub(crate) fn cost(&self) -> u8 {
        match self {
            Through::Seed(c) => c.cost(),
            Through::Kept(b, _) => b.proxy.kind.cost(),
        }
    }
}

/// A row of what was learned a route walks, as the route's chance reads it.
#[derive(Debug, Clone)]
struct Node {
    passed: f64,
    refused: f64,
    /// Its chance before its own counts.
    starts_at: f64,
}

impl Node {
    /// Its chance: the mean of the Beta of its counts ([`measure::chance`]).
    fn mean(&self) -> f64 {
        measure::chance(self.passed, self.refused, self.starts_at)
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
    /// Its chance to be let in, by the learned rows: the geometric mean of its nodes'.
    pub chance: f64,
    /// Its exit's pace (1: as the kind's usual exit).
    pub pace: f64,
    /// The time its document is expected to take.
    pub document_ms: Option<f64>,
    /// A document of the site came through its exit for its kind.
    pub exit_documents: bool,
    /// Its own usual time to a page ready at its exit's pace; none before a page of it was whole.
    pub usual_ms: Option<f64>,
    /// Its usual time, else its kind's at its exit's pace ([`Route::taken_from`]).
    pub taken_ms: Option<f64>,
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

    /// The address it shows the site, as far as it is known.
    pub(crate) fn address(&self) -> Option<Option<&'a str>> {
        match self.exit {
            Some(Through::Seed(c)) if c.kind() == ProxyKind::Rotating => None,
            exit => Some(exit.map(|e| e.id())),
        }
    }

    /// The time `kind_ms` taken as this route's.
    pub(crate) fn taken_from(&self, kind_ms: f64) -> f64 {
        let own = self.own.map_or_default(|(c, _)| c);
        let taken = kind_ms * self.pace * learned::collected_per_whole(&own);
        taken.max(learned::stopped_ms(&own).unwrap_or(0.0))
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
        self.judged_here().is_some_and(learned::failed)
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
    let kept = |b: &'a ExitBinding| Through::Kept(b, seeds.iter().find(|s| s.id() == b.proxy.id));
    if let Some(session) = &kind.session {
        ways.push((State::Session, Some(kept(&session.exit))));
    }
    if let Some(warm) = &kind.warm {
        ways.push((State::Warm, warm.key.exit.as_ref().map(kept)));
    }
    ways
}

/// Why `kind` has no route to a site of `exits` over `seeds`.
pub(crate) fn unrouted(kind: &Kind, seeds: &[ProxyCandidate], exits: Exits) -> Option<String> {
    let ways = ways(kind, seeds, exits);
    if ways
        .iter()
        .any(|(_, exit)| conditions::unplaced(kind.class, *exit, exits).is_none())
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
        for (state, exit) in ways(kind, seeds, exits) {
            routes.push(reckon(kind, state, exit, learned));
        }
    }
    routes
}

fn reckon<'a>(
    kind: &'a Kind,
    state: State,
    exit: Option<Through<'a>>,
    learned: &Learned,
) -> Route<'a> {
    let name = &kind.scraper;
    let own = learned::kind(learned, name, state);
    let counts = own.map_or_default(|(c, _)| c);
    let mut nodes = vec![Node {
        passed: counts.passed,
        refused: counts.refused,
        starts_at: learned::kind_start(learned, name, state),
    }];
    let mut exit_counts = None;
    if let Some(e) = exit {
        let row = Row::Exit {
            scraper: name.clone(),
            kept: state != State::New,
            seed: e.id().to_string(),
        };
        let of_exit = measure::exit(learned, &row);
        let starts_at = match e {
            Through::Seed(_) => measure::group_start(learned, name, &e.group_key()),
            Through::Kept(..) => learned::kept_start(learned, name, e.id(), &e.group_key()),
        };
        let c = of_exit.unwrap_or_default();
        nodes.push(Node {
            passed: c.passed,
            refused: c.refused,
            starts_at,
        });
        exit_counts = of_exit;
        if let Through::Seed(seed) = e {
            let row = Row::Door {
                seed: seed.id().to_string(),
            };
            let c = measure::door(learned, &row).unwrap_or_default();
            nodes.push(Node {
                passed: c.passed,
                refused: c.refused,
                starts_at: measure::door_start(learned, &e.group_key()),
            });
        }
    }
    let chance = geometric_mean(nodes.iter().map(Node::mean));
    let typical_document_ms = measure::typical_document_ms(learned, name);
    let pace = measure::pace(exit_counts.as_ref(), typical_document_ms);
    let usual_ms = own
        .and_then(|(c, _)| learned::usual_ms(&c))
        .map(|ms| ms * pace);
    let mut route = Route {
        kind,
        state,
        exit,
        own,
        chance,
        pace,
        document_ms: typical_document_ms.map(|ms| ms * pace),
        exit_documents: exit_counts.is_some_and(|c| c.documents > 0.0),
        usual_ms,
        taken_ms: None,
    };
    let taken_ms =
        usual_ms.or_else(|| kind_ms(learned, name, state).map(|ms| route.taken_from(ms)));
    route.taken_ms = taken_ms;
    route
}

/// The geometric mean of `chances`.
pub(crate) fn geometric_mean(chances: impl Iterator<Item = f64>) -> f64 {
    let (sum, n) = chances.fold((0.0, 0.0), |(sum, n), c| (sum + c.ln(), n + 1.0));
    (sum / n).exp()
}

/// The time `kind` is known to take to a ready page, before exit pace.
pub(crate) fn kind_ms(learned: &Learned, kind: &ScraperKind, state: State) -> Option<f64> {
    State::ALL
        .into_iter()
        .filter_map(|s| learned::kind(learned, kind, s))
        .filter_map(|(c, _)| learned::usual_ms(&c))
        .reduce(f64::min)
        .or_else(|| learned::kind_usual_ms(learned, kind, state))
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/routes.rs"]
mod tests;
