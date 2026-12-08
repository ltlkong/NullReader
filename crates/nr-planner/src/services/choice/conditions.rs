//! Whether a route may be chosen now (hard conditions), and the preferences: filters applied in
//! order, each skipped if it would leave no route ([`narrowed`]). Pure.
//!
//! The preferences, in order: exits not slowed, refused or held up; exits the task erred through or
//! had its address denied through least; exit groups whose addresses the task had denied least (a
//! refused visitor is its kind's, and counts on neither: owner, 2026-12-08); for the route added
//! beside a late route, exits outside the late route's exit group; exits under their site allowance
//! (`proxies.site_limit`); exits under their running-step limit (`proxies.seed_limit`, session
//! routes exempt); exits in the task's country. Both limits count an exit's address
//! (`nr_shared::proxy_pool::ExitAddress`, as the candidate's usage reads it).

use nr_shared::learning::State;
use nr_shared::model::{EngineClass, ScraperKind};
use nr_shared::proxy_pool::choice::{Exits, ProxyCandidate};

use super::Input;
use super::course::Course;
use super::routes::{Route, Through};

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

/// The routes of `all` the other hard conditions of `input` leave and [`too_long`] leaves out, by
/// kind in its order, each kind once, with why.
pub(crate) fn out_of_time(input: &Input<'_>, all: &[Route<'_>]) -> Vec<String> {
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

/// The exits of the routes `all` that `why` says no such route may go out through, each once, with
/// why: by their marks ([`marked`]), or unplaced for a heavy route ([`unplaced`]).
pub(crate) fn exits_where(
    all: &[Route<'_>],
    why: impl Fn(&Route<'_>) -> Option<String>,
) -> Vec<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for route in all {
        if let Some(exit) = route.exit
            && !found.iter().any(|(seen, _)| seen == exit.id())
            && let Some(why) = why(route)
        {
            found.push((exit.id().to_string(), why));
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
        Through::Kept(b, None) => b.shown_place(true),
    };
    shown.err().map(|unknown| unknown.to_string())
}

/// Whether `route`'s exit works on the site.
pub(crate) fn working(route: &Route<'_>, input: &Input<'_>) -> bool {
    let Some(exit) = route.exit else {
        return true;
    };
    let behind = exit.seed().is_some_and(|s| s.marks.behind());
    !(behind || input.course.slowed.iter().any(|s| s == exit.id()))
}

/// How many times the task erred through `route`'s exit or had its address denied through it.
pub(crate) fn avoided_times(route: &Route<'_>, input: &Input<'_>) -> usize {
    let exit = route.exit_id().map(str::to_string);
    input.course.avoided_exits.get(&exit).copied().unwrap_or(0)
}

/// How many times the site denied the task the address of a seed of `route`'s exit group (none for
/// a route going out directly).
pub(crate) fn group_refusals(route: &Route<'_>, input: &Input<'_>) -> usize {
    route.exit.map_or(0, |exit| {
        input
            .course
            .refused_groups
            .get(&exit.group_key())
            .copied()
            .unwrap_or(0)
    })
}

/// Whether `route`'s exit is outside the group of the late route's exit it is added beside (a route
/// going out directly is).
pub(crate) fn outside_late_group(route: &Route<'_>, input: &Input<'_>) -> bool {
    match (input.beside_late, route.exit) {
        (Some(late), Some(exit)) => exit.group_key() != *late,
        _ => true,
    }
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

/// `routes` narrowed by the preferences in their order.
pub(super) fn narrowed<'r, 'a>(
    mut routes: Vec<&'r Route<'a>>,
    input: &Input<'_>,
) -> Vec<&'r Route<'a>> {
    keep(&mut routes, |r| working(r, input));
    fewest(&mut routes, |r| avoided_times(r, input));
    fewest(&mut routes, |r| group_refusals(r, input));
    keep(&mut routes, |r| outside_late_group(r, input));
    keep(&mut routes, |r| under_allowance(r, input.limit));
    keep(&mut routes, |r| under_seed_limit(r, input.seed_limit));
    keep(&mut routes, |r| {
        r.seed().and_then(ProxyCandidate::country) == Some(input.country)
    });
    routes
}

/// Keeps the routes `test` holds for, when it holds for any.
fn keep(routes: &mut Vec<&Route<'_>>, test: impl Fn(&Route<'_>) -> bool) {
    if routes.iter().any(|r| test(r)) {
        routes.retain(|r| test(r));
    }
}

/// Keeps the routes `times_of` counts the fewest times of.
fn fewest(routes: &mut Vec<&Route<'_>>, times_of: impl Fn(&Route<'_>) -> usize) {
    if let Some(least) = routes.iter().map(|r| times_of(r)).min() {
        routes.retain(|r| times_of(r) == least);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/conditions.rs"]
mod tests;
