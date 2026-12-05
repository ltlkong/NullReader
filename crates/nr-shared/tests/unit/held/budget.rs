use super::*;

#[test]
fn the_bytes_are_divided_in_proportion_and_all_given() {
    let held = SiteHoldings::of(1 << 30);
    assert!(held.total() <= 1 << 30);
    assert!((1 << 30) - held.total() < 8, "all but rounding");
    assert!(held.learned > held.sessions && held.sessions > held.turns);
    assert_eq!(SiteHoldings::NONE.total(), 0);
}
