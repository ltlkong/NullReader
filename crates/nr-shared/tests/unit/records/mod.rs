use super::*;

#[test]
fn a_connection_a_core_at_least_two() {
    assert_eq!(connections(&Machine::of(16 << 30, 8)), 8);
    assert_eq!(connections(&Machine::of(16 << 30, 1)), 2);
}
