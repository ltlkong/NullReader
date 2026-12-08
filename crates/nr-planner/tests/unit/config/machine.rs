use super::*;

#[test]
fn the_share_is_divided_among_the_holdings() {
    let held = Holdings::of(&Machine::of(16 << 30, 8), SHARE.get());
    assert_eq!(held.total, 2 << 30);
    assert_eq!(held.templates, (2 << 30) / 10);
    let given = held.templates + held.site.total();
    assert!(
        given <= held.total && held.total - given < 8,
        "all but rounding"
    );
}
