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
