//! When a route is late. Pure.
//!
//! A route is late when its document has not arrived [`LATE_MULTIPLE`] times its expected time after
//! the scraper took it. Routes with no known time are never late. The scraper hands the task back
//! once and the planner adds one route beside it; the added route cannot trigger another.

use super::routes::Route;

/// How many times its expected time a route's document may take before it is late.
pub(super) const LATE_MULTIPLE: f64 = 3.0;

/// The minimum lateness wait, ms. The timer starts when the scraper takes the route, so 3x a small
/// usual time is within normal variation.
pub(super) const LATE_LEAST_MS: f64 = 2_000.0;

/// How long after its scraper took it `route` is late; none for a route nothing tells a time of.
pub(super) fn after_ms(route: &Route<'_>) -> Option<u64> {
    let expected = route.document_ms.or(route.taken_ms)?;
    Some((LATE_MULTIPLE * expected).max(LATE_LEAST_MS).round() as u64)
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/late.rs"]
mod tests;
