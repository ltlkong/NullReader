//! Whether a route may be chosen now (hard conditions), and what the preferences read of its exit.

use nr_shared::learning::State;
use nr_shared::model::{EngineClass, ScraperKind};
use nr_shared::proxy_pool::choice::{Exits, ProxyCandidate};

use super::course::Course;
use super::routes::{self, Route, Through};
use super::{Input, Kind};

/// Whether a hard condition holds for `route`: it is never chosen.
pub(crate) fn excluded(route: &Route<'_>, input: &Input<'_>) -> bool {
    input.course.kinds_left_out.contains(&route.kind.scraper)
        || (route.state == State::Warm
            && input.course.warm_gone.iter().any(|(kind, exit)| {
                *kind == route.kind.scraper && exit.as_deref() == route.exit_id()
            }))
        || input
            .under_way
            .iter()
            .any(|u| u.scraper == route.kind.scraper && u.exit.as_deref() == route.exit_id())
        || unplaced(route.class(), route.exit, input.exits).is_some()
        || route
            .exit
            .is_some_and(|exit| marked(exit, input.course).is_some())
}

/// Why `route` cannot be done in the `given_ms` a route is given
/// ([`super::time::TimeLeft::route_ms`]).
pub(crate) fn too_long(route: &Route<'_>, given_ms: u64) -> Option<f64> {
    route.taken_ms.filter(|&ms| ms > given_ms as f64)
}

/// The routes of `input` the other hard conditions leave and [`too_long`] leaves out, by kind in
/// its order, each kind once, with why.
pub(crate) fn out_of_time(input: &Input<'_>) -> Vec<String> {
    let all = routes::all(input.kinds, input.seeds, input.exits, input.learned);
    let mut found: Vec<(&ScraperKind, usize, f64)> = Vec::new();
    for route in all.iter().filter(|r| !excluded(r, input)) {
        let Some(ms) = too_long(route, input.left.route_ms()) else {
            continue;
        };
        match found
            .iter_mut()
            .find(|(kind, ..)| **kind == route.kind.scraper)
        {
            Some((_, n, fastest)) => {
                *n += 1;
                *fastest = fastest.min(ms);
            }
            None => found.push((&route.kind.scraper, 1, ms)),
        }
    }
    found
        .into_iter()
        .map(|(kind, n, fastest)| {
            let routes = if n == 1 { "route" } else { "routes" };
            format!(
                "{n} {routes} of {kind} left out: expected to take {fastest:.0} ms at the least, \
                 more than the {}",
                input.left
            )
        })
        .collect()
}

/// Why no route may go out through `exit`.
pub(crate) fn marked(exit: Through<'_>, course: &Course) -> Option<String> {
    let marks = exit.seed().map_or_default(|s| s.marks);
    let seed = exit.id();
    let group = exit.group_key();
    if marks.down || course.down.iter().any(|s| s == seed) {
        Some("it is down: its proxy itself could not be used".into())
    } else if marks.left_out || course.left_out.contains(&group) {
        Some(format!(
            "its group {group} is left out on the site: its proxy did not open the way there"
        ))
    } else {
        None
    }
}

/// The exits the routes of `kinds` over `seeds` to a site of `exits` may not go out through by
/// their marks, each once, with why ([`marked`]).
pub(crate) fn marked_exits(
    kinds: &[Kind],
    seeds: &[ProxyCandidate],
    exits: Exits,
    course: &Course,
) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for kind in kinds {
        for (_, exit) in routes::ways(kind, seeds, exits) {
            if let Some(exit) = exit
                && let Some(why) = marked(exit, course)
                && !found.iter().any(|(seen, _)| seen == exit.id())
            {
                found.push((exit.id().to_string(), why));
            }
        }
    }
    found
}

/// Why a route of `class` may not go out through `exit` to a site of `exits`.
pub(crate) fn unplaced(
    class: EngineClass,
    exit: Option<Through<'_>>,
    exits: Exits,
) -> Option<String> {
    if class != EngineClass::Heavy || exits == Exits::Direct {
        return None;
    }
    place_unknown(exit?)
}

/// What is not known of the place a page through `exit` must show.
pub(crate) fn place_unknown(exit: Through<'_>) -> Option<String> {
    let shown = match exit {
        Through::Seed(c) | Through::Kept(_, Some(c)) => c.state.shown_place(true),
        Through::Kept(b, None) => b.proxy.shown_place(true),
    };
    shown.err().map(|unknown| unknown.to_string())
}

/// The exits the routes of `kinds` over `seeds` to a site of `exits` may not go out through, each
/// once, with why ([`unplaced`]).
pub(crate) fn unplaced_exits(
    kinds: &[Kind],
    seeds: &[ProxyCandidate],
    exits: Exits,
) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for kind in kinds {
        for (_, exit) in routes::ways(kind, seeds, exits) {
            if let (Some(exit), Some(why)) = (exit, unplaced(kind.class, exit, exits))
                && !found.iter().any(|(seen, _)| seen == exit.id())
            {
                found.push((exit.id().to_string(), why));
            }
        }
    }
    found
}

/// Whether `route`'s exit works on the site.
pub(crate) fn working(route: &Route<'_>, input: &Input<'_>) -> bool {
    let Some(exit) = route.exit else {
        return true;
    };
    let behind = exit.seed().is_some_and(|s| s.marks.behind());
    !(behind || input.course.slowed.iter().any(|s| s == exit.id()))
}

/// How many times the task erred or was refused through `route`'s exit.
pub(crate) fn avoided_times(route: &Route<'_>, input: &Input<'_>) -> usize {
    let exit = route.exit_id().map(str::to_string);
    input.course.avoided_exits.get(&exit).copied().unwrap_or(0)
}

/// Whether `route`'s exit is under its allowance on the site.
pub(crate) fn under_allowance(route: &Route<'_>, limit: u64) -> bool {
    route.seed().is_none_or(|seed| !seed.over_limit(limit))
}

/// Whether `route`'s exit is under its running-step limit (`proxies.seed_limit`, all sites and
/// kinds).
pub(crate) fn under_seed_limit(route: &Route<'_>, seed_limit: u64) -> bool {
    route.state == State::Session
        || route
            .seed()
            .is_none_or(|seed| !seed.at_seed_limit(seed_limit))
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/conditions.rs"]
mod tests;
