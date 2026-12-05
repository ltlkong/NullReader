use super::*;

#[test]
fn seconds_or_a_date() {
    assert_eq!(retry_after_ms("120", 0), Some(120_000));
    assert_eq!(retry_after_ms(" 7 ", 0), Some(7_000));
    assert_eq!(retry_after_ms("0", 0), None);
    // Sun, 06 Nov 1994 08:49:37 GMT is 784111777 s after the epoch.
    let now = 784_111_777_000 - 30_000;
    assert_eq!(
        retry_after_ms("Sun, 06 Nov 1994 08:49:37 GMT", now),
        Some(30_000)
    );
    assert_eq!(
        retry_after_ms("Sun, 06 Nov 1994 08:49:37 GMT", now + 60_000),
        None
    );
    assert_eq!(retry_after_ms("soon", 0), None);
    assert_eq!(retry_after_ms("-5", 0), None);
    assert_eq!(retry_after_ms("", 0), None);
}
