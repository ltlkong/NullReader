//! What a task asks of its page, and element traces kept in memory, for the tests of this crate's
//! parsers.

use std::sync::Arc;

use nr_shared::model::{Selectors, SiteKeys};
use nr_shared::time::Clock;
use nr_testing::element_traces::MemoryElementTraceStore;

use crate::{Asked, ElementTraces};

/// When the tests' element traces start their time.
pub(crate) const NOW: u64 = 1_700_000_000_000;

/// A page of `https://site.example` that names no selector.
pub(crate) fn asked() -> Arc<Asked> {
    asked_of("https://site.example/page", None, Selectors::new())
}

/// The page at `url`, its address matched to `template` if given, read by `selectors`.
pub(crate) fn asked_of(url: &str, template: Option<&str>, selectors: Selectors) -> Arc<Asked> {
    let origin = url::Url::parse(url)
        .expect("a test's address")
        .origin()
        .ascii_serialization();
    Arc::new(Asked {
        url: Some(url.into()),
        site: Some(SiteKeys {
            origin,
            template: template.map(String::from),
        }),
        selectors,
        looped: std::collections::BTreeSet::new(),
    })
}

/// Element traces kept in memory, read by a clock simulated from [`NOW`].
pub(crate) fn element_traces_in_memory() -> (ElementTraces, Arc<MemoryElementTraceStore>) {
    let clock = Clock::simulated(NOW);
    let store = Arc::new(MemoryElementTraceStore::new(clock));
    (ElementTraces::new(store.clone(), clock), store)
}

/// Element traces kept in memory, read by a clock simulated from [`NOW`].
pub(crate) fn element_traces() -> ElementTraces {
    element_traces_in_memory().0
}
