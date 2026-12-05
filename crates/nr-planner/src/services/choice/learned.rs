//! What the learned rows say of a route's kind: a chance to be let in and a usual time. Pure.
//!
//! A row is taken from the first scope that judged it (template, site, then vendor). A state with no
//! row of its own starts from the kind's other states, at even odds.

use nr_shared::learning::measure::{self, Scope};
use nr_shared::learning::{Counts, Learned, Row, State};
use nr_shared::model::{GroupKey, ScraperKind};

/// Where a kind's row is read, nearest first.
const KIND_SCOPES: [Scope; 3] = [Scope::Template, Scope::Site, Scope::Vendor];
/// Where a kind's usual time is read when no state of it has one nearer.
const TIME_SCOPES: [Scope; 4] = [
    Scope::Template,
    Scope::Site,
    Scope::Vendor,
    Scope::Everywhere,
];

/// A kind in a state's own row.
pub(super) fn kind(learned: &Learned, kind: &ScraperKind, state: State) -> Option<(Counts, Scope)> {
    let row = Row::Kind {
        scraper: kind.clone(),
        state,
    };
    measure::own(learned, &row, &KIND_SCOPES)
}

/// Where a kind in `state` starts.
pub(super) fn kind_start(learned: &Learned, kind: &ScraperKind, state: State) -> f64 {
    let spoken = [Scope::Template, Scope::Site]
        .into_iter()
        .find_map(|scope| {
            let rows = scope.rows(learned);
            let (mut passed, mut refused) = (0.0, 0.0);
            for other in State::ALL.into_iter().filter(|s| *s != state) {
                let row = Row::Kind {
                    scraper: kind.clone(),
                    state: other,
                };
                if let Some(c) = rows.get(&row) {
                    if state.passes_of(other) {
                        passed += c.passed;
                    }
                    if state.refusals_of(other) {
                        refused += c.refused;
                    }
                }
            }
            (passed + refused > 0.0).then_some((passed, refused))
        });
    measure::start(spoken)
}

/// Where a kept exit through `seed` starts: the seed's new visitors' passes, from its group's
/// passes.
pub(super) fn kept_start(
    learned: &Learned,
    kind: &ScraperKind,
    seed: &str,
    group: &GroupKey,
) -> f64 {
    let group_passes = group.named().then(|| group.clone()).and_then(|group| {
        let row = Row::Group {
            scraper: kind.clone(),
            group,
        };
        measure::exit(learned, &row)
    });
    let from = measure::start(group_passes.map(|c| (c.passed, 0.0)));
    let plain = Row::Exit {
        scraper: kind.clone(),
        kept: false,
        seed: seed.to_string(),
    };
    let passed = measure::exit(learned, &plain).map_or(0.0, |c| c.passed);
    measure::chance(passed, 0.0, from)
}

/// The usual time to a page ready of a row; none before a whole page.
pub(super) fn usual_ms(c: &Counts) -> Option<f64> {
    (c.whole > 0.0).then(|| c.whole_ms / c.whole * collected_per_whole(c))
}

/// How many pages a row collected for each whole one, as `(collected + 1) / (whole + 1)`.
pub(super) fn collected_per_whole(c: &Counts) -> f64 {
    (c.collected + 1.0) / (c.whole + 1.0)
}

/// Whether a row counts a failure.
pub(super) fn failed(c: &Counts) -> bool {
    c.refused > 0.0 || c.collected > c.whole
}

/// How long a part ran at least, by its stopped steps: their time on average.
pub(super) fn stopped_ms(c: &Counts) -> Option<f64> {
    (c.stopped > 0.0).then(|| c.stopped_ms / c.stopped)
}

/// The usual time of `kind` where it is known nearest.
pub(super) fn kind_usual_ms(learned: &Learned, kind: &ScraperKind, state: State) -> Option<f64> {
    TIME_SCOPES.into_iter().find_map(|scope| {
        let rows = scope.rows(learned);
        let at = |state| {
            rows.get(&Row::Kind {
                scraper: kind.clone(),
                state,
            })
            .and_then(usual_ms)
        };
        at(state).or_else(|| State::ALL.into_iter().filter_map(at).reduce(f64::min))
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/learned.rs"]
mod tests;
