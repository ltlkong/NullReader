use super::*;

#[test]
fn sized_from_the_memory() {
    assert_eq!(
        in_flight(&Machine::of(16 << 30, 8)),
        16_384,
        "4 GiB of 256 KiB bodies"
    );
    assert_eq!(in_flight(&Machine::of(64 << 10, 1)), 1);
}

#[test]
fn uploads_are_sized_from_the_memory_by_their_own_limit() {
    assert_eq!(
        uploads_in_flight(&Machine::of(16 << 30, 8)),
        64,
        "4 GiB of 64 MiB forms"
    );
    assert_eq!(uploads_in_flight(&Machine::of(64 << 20, 1)), 1);
}
