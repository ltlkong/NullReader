use super::*;

#[test]
fn an_entry_is_its_origin_and_its_address_without_the_fragment() {
    assert_eq!(
        entry_key(None, "https://cdn.example/app.js#top"),
        "- https://cdn.example/app.js"
    );
    assert_eq!(
        entry_key(Some("https://shop.example"), "https://cdn.example/app.js"),
        "https://shop.example https://cdn.example/app.js"
    );
    assert_ne!(
        entry_key(Some("https://a.example"), "https://cdn.example/f.woff2"),
        entry_key(Some("https://b.example"), "https://cdn.example/f.woff2"),
        "another origin may be given other CORS headers"
    );
}

#[test]
fn a_head_is_kept_a_millisecond_at_least_and_seven_days_at_most() {
    assert_eq!(head_kept_ms(Duration::ZERO), 1);
    assert_eq!(head_kept_ms(Duration::from_secs(60)), 60_000);
    assert_eq!(head_kept_ms(Duration::from_hours(8760)), 7 * 86_400_000);
}

#[test]
fn bodies_are_kept_fifteen_days() {
    assert_eq!(HEAD_KEPT_AT_MOST_MS, 7 * 86_400_000);
    assert_eq!(BODY_PUT_AGAIN_AFTER_MS, 7 * 86_400_000);
    assert_eq!(BODY_KEPT_DAYS, 15);
}
