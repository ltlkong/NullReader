use std::sync::Arc;

use nr_shared::element_traces::ElementTraceStore;
use nr_shared::model::{Selectors, SiteKeys};
use nr_shared::time::Clock;

/// What the task asks of its page beyond its formats, read from the task with them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked {
    /// The address the task fetches, normalized: the one its plan's template was matched to.
    pub url: String,
    /// The site its plan was made for: its origin, and the template its address was matched to, if
    /// any.
    pub site: SiteKeys,
    /// The values the request reads off its page, by name: its selectors.
    pub selectors: Selectors,
}

/// What the sites keep of the elements selectors found ([`nr_shared::element_traces`]), and the
/// clock their time is read by.
#[derive(Clone)]
pub struct ElementTraces {
    /// Where they are kept.
    pub store: Arc<dyn ElementTraceStore>,
    /// What their time is read by.
    pub clock: Clock,
}

impl ElementTraces {
    /// The traces kept in `store`, their time read by `clock`.
    pub fn new(store: Arc<dyn ElementTraceStore>, clock: Clock) -> Self {
        Self { store, clock }
    }
}

impl std::fmt::Debug for ElementTraces {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ElementTraces")
            .field("clock", &self.clock)
            .finish_non_exhaustive()
    }
}
