use std::time::Duration;

use super::*;

#[tokio::test(start_paused = true)]
async fn the_wait_ends_at_the_expiry() {
    let told = Notify::new();
    let start = Instant::now();
    until_or_told(Some(start + Duration::from_secs(5)), &told).await;
    assert_eq!(start.elapsed(), Duration::from_secs(5));
}

#[tokio::test(start_paused = true)]
async fn a_notice_ends_the_wait_before_the_expiry_and_one_given_before_is_kept() {
    let told = Notify::new();
    told.notify_one();
    let start = Instant::now();
    until_or_told(Some(start + Duration::from_secs(5)), &told).await;
    assert_eq!(start.elapsed(), Duration::ZERO);
    told.notify_one();
    until_or_told(None, &told).await;
    assert_eq!(start.elapsed(), Duration::ZERO);
}
