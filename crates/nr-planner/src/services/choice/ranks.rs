//! The ranks: route order, where the first rank that separates two routes decides. Pure.
//!
//! On a seen site: light kinds with no failure first, then the least expected time and the better
//! chance, then the tier (a site session, then warm state, then new visitor), the ladder, soft. On a
//! site never seen: the tier, the ladder, then the learned rows. Then the exit's pace (its speed,
//! the upkeep check's one measure of it), cost, rest and health; last the seed id and kind name, so
//! the same rows give the same choice.
//!
//! Also whether the site was seen (any kind of the choice was judged there, [`site_seen`]), and a
//! route and what the learned rows say of it as worded in `Plan::notes` ([`expectation`]).

use std::cmp::Ordering;

use nr_shared::learning::{Counts, Learned, Row, State};
use nr_shared::proxy_pool::choice::ProxyCandidate;
use strum::VariantArray as _;

use super::Kind;
use super::routes::{Route, Through};

/// Of `a` and `b`, which goes first by the ranks on a site `seen` or never seen.
///
/// On a site seen, a route carrying a session or on a warm page and a new visitor are compared by
/// their expected times like any two routes; the tier only parts two the learned rows leave level
/// (2026-12-07: a kept session whose exit is slow is not the fastest way).
pub(super) fn order(a: &Route<'_>, b: &Route<'_>, seen: bool) -> Ordering {
    let by_learned = |a: &Route<'_>, b: &Route<'_>| {
        compare(a.expected, b.expected).then_with(|| compare(b.chance, a.chance))
    };
    let first = if seen {
        lighter(a)
            .cmp(&lighter(b))
            .then_with(|| by_learned(a, b))
            .then(tier(a.state).cmp(&tier(b.state)))
            .then(ladder(a).cmp(&ladder(b)))
    } else {
        tier(a.state)
            .cmp(&tier(b.state))
            .then(ladder(a).cmp(&ladder(b)))
            .then_with(|| by_learned(a, b))
    };
    first
        .then_with(|| compare(a.pace, b.pace))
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
    match best.state {
        State::Cached => "a page an earlier task stored, before every route that fetches it".into(),
        _ if seen && best.light_first() => {
            format!("{LIGHT_FIRST}; then the least expected time, {expectation}")
        }
        _ if seen => format!("the least expected time, {expectation}"),
        State::Session => {
            format!("a site never seen, a session of it, kept states first: {expectation}")
        }
        State::Warm => {
            format!("a site never seen, warm on the origin, kept states first: {expectation}")
        }
        State::New => format!("a site never seen, the ladder first: {expectation}"),
    }
}

/// The tier of a state: a stored page, then a session, then a warm state, then a new visitor. On a
/// site seen it only parts routes the learned rows leave level.
fn tier(state: State) -> u8 {
    match state {
        State::Cached => 0,
        State::Session => 1,
        State::Warm => 2,
        State::New => 3,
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

/// When its exit was last given a route: its seed's last use, on any site, a rotating seed's as
/// any.
fn rested(r: &Route<'_>) -> u64 {
    r.seed().map_or(0, ProxyCandidate::last_used_ms)
}

/// The start of its exit's healthy streak, an unknown one last.
fn streak(r: &Route<'_>) -> u64 {
    r.seed().map_or(u64::MAX, ProxyCandidate::streak)
}

/// Whether a kind of `kinds` was judged on the site, by `learned`.
pub(super) fn site_seen(learned: &Learned, kinds: &[Kind]) -> bool {
    kinds.iter().any(|kind| {
        State::VARIANTS.iter().copied().any(|state| {
            let row = Row::Kind {
                scraper: kind.scraper.clone(),
                state,
            };
            [learned.template.get(&row), learned.site.get(&row)]
                .into_iter()
                .flatten()
                .any(Counts::judged)
        })
    })
}

/// Why a light route goes before every heavy route on a seen site (`order`).
pub(super) const LIGHT_FIRST: &str =
    "light first, no failure of it in the site's learned rows (refused, or a page not whole)";

/// A route as a sentence: `light-a (session) through isp-3 (kept)`.
pub(super) fn sentence(route: &Route<'_>) -> String {
    let exit = match route.exit {
        Some(Through::Seed(seed)) => format!("through {}", seed.id()),
        Some(Through::Kept(kept, _)) => format!("through {} (kept)", kept.id),
        None => "directly".to_string(),
    };
    format!("{} ({}) {exit}", route.kind.scraper, route.state.as_str())
}

/// How fast a route's exit is taken to be, and from what.
fn exit_words(route: &Route<'_>) -> Option<String> {
    route.exit?;
    Some(match route.seed().and_then(ProxyCandidate::download_ms) {
        Some(ms) => format!(
            "its exit's pace {:.2}, its check's download {ms} ms against the seeds' median",
            route.pace
        ),
        None => "its exit's speed not measured, taken at the seeds' median".to_string(),
    })
}

/// A route's expectation by the learned rows.
pub(super) fn expectation(route: &Route<'_>) -> String {
    let usual = match (route.usual_ms, route.taken_ms) {
        (Some(ms), _) => format!("{ms:.0} ms"),
        (None, Some(ms)) => format!("unknown, taken as {ms:.0} ms"),
        (None, None) => "unknown".to_string(),
    };
    let exit = exit_words(route).map_or(String::new(), |w| format!(" ({w})"));
    let failed = route
        .failed_ms
        .map_or(String::new(), |ms| format!(", a failed end {ms:.0} ms"));
    let door = route
        .door
        .and_then(|door| door.failed_ms)
        .map_or(String::new(), |ms| {
            format!(", turned away at its door in {ms:.0} ms")
        });
    format!(
        "{}: usual {usual}{exit}{failed}{door}, chance {:.2}",
        sentence(route),
        route.chance
    )
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/ranks.rs"]
mod tests;
