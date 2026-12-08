use super::*;

/// 2026-11-30 12:00 UTC.
const NOON: u64 = 1_796_040_000_000;

#[test]
fn a_day_is_the_epochs_utc_day() {
    let day = day_of(NOON);
    assert_eq!(day_of(day_start_ms(day)), day);
    assert_eq!(day_of(day_start_ms(day) - 1), day - 1);
    assert_eq!(day_of(day_start_ms(day + 1)), day + 1);
}

#[test]
fn a_day_is_named_and_read_back_one_way() {
    let day = day_of(NOON);
    assert_eq!(day_name(day), "20261130");
    assert_eq!(day_named("20261130"), Some(day));
    assert_eq!(day_name(0), "19700101");
    assert_eq!(day_named("19700101"), Some(0));
}

#[test]
fn a_name_of_another_shape_names_no_day() {
    for name in [
        "2026113",
        "2026-11-30",
        "20261131",
        "19691231",
        "x",
        "",
        "020261130",
    ] {
        assert_eq!(day_named(name), None, "{name}");
    }
}

/// An id is a UUID v7 of the clock's time: ids made later order after, a simulated clock's too.
#[tokio::test(start_paused = true)]
async fn a_new_id_is_a_uuid_v7_of_the_clocks_time() {
    let clock = Clock::simulated(NOON);
    let first = clock.new_id();
    assert_eq!(first.get_version_num(), 7);
    let (secs, nanos) = first.get_timestamp().expect("a time").to_unix();
    assert_eq!(secs * 1_000 + u64::from(nanos / 1_000_000), NOON);
    tokio::time::advance(std::time::Duration::from_millis(5)).await;
    let later = clock.new_id();
    let (secs, nanos) = later.get_timestamp().expect("a time").to_unix();
    assert_eq!(secs * 1_000 + u64::from(nanos / 1_000_000), NOON + 5);
    assert!(later > first);
}

#[tokio::test(start_paused = true)]
async fn the_wait_ends_at_the_expiry() {
    let told = Notify::new();
    let start = tokio::time::Instant::now();
    until_or_told(Some(start + Duration::from_secs(5)), &told).await;
    assert_eq!(start.elapsed(), Duration::from_secs(5));
}

#[tokio::test(start_paused = true)]
async fn a_notice_ends_the_wait_before_the_expiry_and_one_given_before_is_kept() {
    let told = Notify::new();
    told.notify_one();
    let start = tokio::time::Instant::now();
    until_or_told(Some(start + Duration::from_secs(5)), &told).await;
    assert_eq!(start.elapsed(), Duration::ZERO);
    told.notify_one();
    until_or_told(None, &told).await;
    assert_eq!(start.elapsed(), Duration::ZERO);
}
