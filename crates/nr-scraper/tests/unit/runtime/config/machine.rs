use super::*;

#[test]
fn a_quarter_of_the_share_goes_to_the_bundles_a_16th_to_the_kept_connections_and_the_filings() {
    let held = Holdings::of(&Machine::of(16 << 30, 8), SHARE.get());
    assert_eq!(held.bundles, 256 << 20);
    assert_eq!(held.connections, 64 << 20);
    assert_eq!(held.filings, 64 << 20);
    assert_eq!(held.resources, 640 << 20);
}

/// The sizes of `machine`, paced by a sampler on it (its capacities start at its cores).
fn sized(machine: &Machine) -> Sizes {
    Sizes::of(machine, SHARE.get(), &machine.sampler().unwrap())
}

#[tokio::test]
async fn pages_stand_within_the_browser_room_and_the_rest_at_the_cores() {
    let sizes = sized(&Machine::of(16 << 30, 8));
    assert_eq!(sizes.heavy.room, 32, "half of 16 GiB at 256 MiB a page");
    assert_eq!(
        sizes.heavy.pages.ceiling(),
        Some(31),
        "one place kept for the measurement page"
    );
    assert_eq!(sizes.heavy.pages.current(), 8);
    for at_once in [
        &sizes.heavy.steps,
        &sizes.light.steps,
        &sizes.filings.at_once,
    ] {
        assert_eq!(at_once.ceiling(), None);
        assert_eq!(at_once.current(), 8);
    }
    assert_eq!(sizes.light.connections, sizes.held.connections);
    assert_eq!(sizes.filings.bytes, sizes.held.filings);
}

#[tokio::test]
async fn pages_are_bounded_by_the_room_for_them() {
    let sizes = sized(&Machine::of(1 << 30, 8));
    assert_eq!(sizes.heavy.room, 2);
    assert_eq!(
        sizes.heavy.pages.current(),
        1,
        "the other is the measurement's"
    );
    let tiny = sized(&Machine::of(64 << 20, 1));
    assert_eq!(tiny.heavy.room, 1, "never none");
    assert_eq!(tiny.heavy.pages.current(), 1);
}
