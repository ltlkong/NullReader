//! The ranks: route order, where the first rank that separates two routes decides. Pure.
//!
//! In order: tier (site session, then warm state, then new visitor); on a seen site, light kinds
//! with no failure first, then least expected time; the ladder, soft; exit pace, health, cost and
//! rest; last the seed id and kind name, so the same rows give the same choice.

use std::cmp::Ordering;

use nr_shared::learning::State;

use super::routes::Route;
use super::words;

/// `route`'s expected time to a whole page.
pub(super) fn expected(route: &Route<'_>) -> f64 {
    route.taken_ms.unwrap_or(f64::INFINITY) / route.chance
}

/// Of `a` and `b`, which goes first by the ranks on a site `seen` or never seen.
pub(super) fn order(a: &Route<'_>, b: &Route<'_>, seen: bool) -> Ordering {
    let by_learned = |a: &Route<'_>, b: &Route<'_>| {
        compare(expected(a), expected(b)).then_with(|| compare(b.chance, a.chance))
    };
    tier(a.state)
        .cmp(&tier(b.state))
        .then_with(|| {
            if seen {
                lighter(a).cmp(&lighter(b))
            } else {
                Ordering::Equal
            }
        })
        .then_with(|| {
            if seen {
                by_learned(a, b)
            } else {
                Ordering::Equal
            }
        })
        .then(ladder(a).cmp(&ladder(b)))
        .then_with(|| {
            if seen {
                Ordering::Equal
            } else {
                by_learned(a, b)
            }
        })
        .then_with(|| compare(a.pace, b.pace))
        .then(check(a).cmp(&check(b)))
        .then(cost(a).cmp(&cost(b)))
        .then(rested(a).cmp(&rested(b)))
        .then(streak(a).cmp(&streak(b)))
        .then(a.exit_id().cmp(&b.exit_id()))
        .then(a.kind.scraper.cmp(&b.kind.scraper))
        .then(a.state.cmp(&b.state))
}

/// Why `best`, first by the ranks on a site `seen` or never seen, is chosen, its `expectation` said
/// after.
pub(super) fn because(best: &Route<'_>, seen: bool, expectation: &str) -> String {
    let light = words::LIGHT_FIRST;
    let light_first = seen && best.light_first();
    match best.state {
        State::Session if light_first => {
            format!("a session of the site, kept states first; {light}: {expectation}")
        }
        State::Session => format!("a session of the site, kept states first: {expectation}"),
        State::Warm if light_first => {
            format!("warm on the origin, kept states first; {light}: {expectation}")
        }
        State::Warm => format!("warm on the origin, kept states first: {expectation}"),
        State::New if light_first => {
            format!("{light}; then the least expected time, {expectation}")
        }
        State::New if seen => format!("the least expected time, {expectation}"),
        State::New => format!("a site never seen, the ladder first: {expectation}"),
    }
}

/// The tier of a state: a session, then a warm state, then a new visitor.
fn tier(state: State) -> u8 {
    match state {
        State::Session => 0,
        State::Warm => 1,
        State::New => 2,
    }
}

/// Light first: a light route the site's learned rows count no failure of before every other
/// ([`Route::light_first`]).
fn lighter(r: &Route<'_>) -> u8 {
    u8::from(!r.light_first())
}

/// Its kind's place on the ladder, soft: one with no free place after those with one.
fn ladder(r: &Route<'_>) -> (bool, usize) {
    (r.kind.full, r.kind.rung)
}

fn compare(a: f64, b: f64) -> Ordering {
    a.partial_cmp(&b).unwrap_or(Ordering::Equal)
}

fn cost(r: &Route<'_>) -> u8 {
    r.exit.map_or(0, |e| e.cost())
}

/// When its exit was last given a route.
fn rested(r: &Route<'_>) -> u64 {
    match r.address() {
        None => u64::MAX,
        Some(_) => r.seed().map_or(
            0,
            nr_shared::proxy_pool::choice::ProxyCandidate::last_used_ms,
        ),
    }
}

/// The start of its exit's healthy streak, an unknown one last.
fn streak(r: &Route<'_>) -> u64 {
    r.seed().map_or(
        u64::MAX,
        nr_shared::proxy_pool::choice::ProxyCandidate::streak,
    )
}

/// Its exit's check time, an unknown one last.
fn check(r: &Route<'_>) -> u64 {
    r.seed().map_or(
        u64::MAX,
        nr_shared::proxy_pool::choice::ProxyCandidate::speed_ms,
    )
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/ranks.rs"]
mod tests;
