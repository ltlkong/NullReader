//! What a site learns of a selector from one page, and whether a missing one is refound by its
//! trace.

use nr_shared::element_traces::{ElementTrace, KeptElement, Presence};

/// How a selector fared on one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seen {
    /// Found, on every item of the list it read, or not read as a list.
    All,
    /// Found on some items of its list and lacking on others.
    Some,
    /// Not found.
    None,
}

/// What one page adds to what is kept of a selector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Learned {
    /// The trace of the element its selector found.
    pub trace: Option<ElementTrace>,
    /// The presence it showed for the first time.
    pub presence: Option<Presence>,
}

/// Whether a selector that found nothing on a page is read by its kept trace.
pub(crate) fn may_refind(kept: &KeptElement) -> bool {
    kept.trace.is_some() && kept.presence != Some(Presence::Optional)
}

/// The presence a page shows that was not kept before (`optional` stands over `missed`); none for
/// none.
fn presence_seen(before: Option<Presence>, seen: Seen) -> Option<Presence> {
    match (before, seen) {
        (Some(Presence::Optional), _) => None,
        (_, Seen::Some) | (Some(Presence::Missed), Seen::All) => Some(Presence::Optional),
        (None, Seen::None) => Some(Presence::Missed),
        _ => None,
    }
}

/// What one page adds to what is kept of a selector.
pub(crate) fn learned_of(kept: &KeptElement, found: Option<ElementTrace>, seen: Seen) -> Learned {
    Learned {
        trace: found,
        presence: presence_seen(kept.presence, seen),
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/selected/services/reads/presence.rs"]
mod tests;
