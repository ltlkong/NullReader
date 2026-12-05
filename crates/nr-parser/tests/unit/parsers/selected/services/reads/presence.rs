//! A selector is found again by its trace only while it has always been found.

use std::collections::BTreeMap;

use nr_shared::element_traces::KeptTrace;

use super::*;

fn trace() -> ElementTrace {
    ElementTrace {
        tag: "span".into(),
        attributes: BTreeMap::new(),
        text: "$5".into(),
        path: "html body span".into(),
        place: "1.0".into(),
        parent: None,
        siblings: String::new(),
        children: String::new(),
    }
}

fn kept(traced: bool, presence: Option<Presence>) -> KeptElement {
    KeptElement {
        trace: traced.then(|| KeptTrace {
            trace: trace(),
            forgotten_at_ms: 0,
        }),
        presence,
        place: 0,
    }
}

#[test]
fn only_a_selector_always_found_is_found_again_by_its_trace() {
    assert!(may_refind(&kept(true, None)));
    assert!(may_refind(&kept(true, Some(Presence::Missed))));
    assert!(!may_refind(&kept(true, Some(Presence::Optional))));
    assert!(!may_refind(&kept(false, None)));
}

#[test]
fn a_page_teaches_the_presence_it_shows_for_the_first_time() {
    use Presence::{Missed, Optional};
    for (before, seen, learned) in [
        (None, Seen::All, None),
        (None, Seen::Some, Some(Optional)),
        (None, Seen::None, Some(Missed)),
        // Lacking before, found now: optional.
        (Some(Missed), Seen::All, Some(Optional)),
        (Some(Missed), Seen::Some, Some(Optional)),
        (Some(Missed), Seen::None, None),
        // Optional stands over missed, and is never learned again.
        (Some(Optional), Seen::All, None),
        (Some(Optional), Seen::Some, None),
        (Some(Optional), Seen::None, None),
    ] {
        let taught = learned_of(&kept(true, before), Some(trace()), seen);
        assert_eq!(taught.presence, learned, "{before:?} {seen:?}");
        assert_eq!(taught.trace, Some(trace()));
    }
}
