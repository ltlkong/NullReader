//! Whether the site was seen: any kind of the choice was judged there.

use nr_shared::learning::{Counts, Learned, Row, State};

use super::Kind;

/// Whether a kind of `kinds` was judged on the site, by `learned`.
pub(super) fn site_seen(learned: &Learned, kinds: &[Kind]) -> bool {
    kinds.iter().any(|kind| {
        State::ALL.into_iter().any(|state| {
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

#[cfg(test)]
#[path = "../../../tests/unit/services/choice/knowledge.rs"]
mod tests;
