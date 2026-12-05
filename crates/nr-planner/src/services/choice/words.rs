//! A route and what the learned rows say of it, as worded in `Plan::notes`.

use super::routes::{Route, Through};

/// Why a light route goes before the heavy routes of its tier on a seen site (`super::ranks`).
pub(super) const LIGHT_FIRST: &str =
    "light first, no failure of it in the site's learned rows (refused, or a page not whole)";

/// A route as a sentence: `light-a (session) through isp-3 (kept)`.
pub(super) fn sentence(route: &Route<'_>) -> String {
    let exit = match route.exit {
        Some(Through::Seed(seed)) => format!("through {}", seed.id()),
        Some(Through::Kept(binding, _)) => format!("through {} (kept)", binding.proxy.id),
        None => "directly".to_string(),
    };
    format!("{} ({}) {exit}", route.kind.scraper, route.state.as_str())
}

/// How fast a route's exit is taken to be, and from what.
fn exit_words(route: &Route<'_>) -> Option<String> {
    route.exit?;
    if route.exit_documents {
        return Some(format!(
            "its exit at {:.2} times the usual time to the document, from its documents",
            route.pace
        ));
    }
    let check = route.seed().map_or("no check time".to_string(), |s| {
        format!("its check {} ms", s.speed_ms())
    });
    Some(format!(
        "its exit at the usual time to the document, no document of the site having come through it; {check}"
    ))
}

/// A route's expectation by the learned rows.
pub(super) fn expectation(route: &Route<'_>) -> String {
    let usual = match (route.usual_ms, route.taken_ms) {
        (Some(ms), _) => format!("{ms:.0} ms"),
        (None, Some(ms)) => format!("unknown, taken as {ms:.0} ms"),
        (None, None) => "unknown".to_string(),
    };
    let exit = exit_words(route).map_or(String::new(), |w| format!(" ({w})"));
    format!(
        "{}: usual {usual}{exit}, chance {:.2}",
        sentence(route),
        route.chance
    )
}
