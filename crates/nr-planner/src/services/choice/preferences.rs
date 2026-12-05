//! The preferences: filters applied in order, each skipped if it would leave no route. Pure.
//!
//! In order: exits not slowed or refused on the site; exits the task erred or was refused through
//! least; exits under their site allowance (`proxies.site_limit`); exits under their running-step
//! limit (`proxies.seed_limit`, session routes exempt); exits in the task's country.

use super::Input;
use super::conditions;
use super::routes::Route;

/// `routes` narrowed by the preferences in their order.
pub(super) fn narrowed<'r, 'a>(
    mut routes: Vec<&'r Route<'a>>,
    input: &Input<'_>,
) -> Vec<&'r Route<'a>> {
    keep(&mut routes, |r| conditions::working(r, input));
    fewest(&mut routes, |r| conditions::avoided_times(r, input));
    keep(&mut routes, |r| conditions::under_allowance(r, input.limit));
    keep(&mut routes, |r| {
        conditions::under_seed_limit(r, input.seed_limit)
    });
    keep(&mut routes, |r| {
        r.seed()
            .and_then(|s| s.country())
            .is_some_and(|m| m.eq_ignore_ascii_case(input.country))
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
