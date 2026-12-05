use super::*;

#[test]
fn endpoint_is_a_devtools_address() {
    assert_eq!(
        endpoint("ws://lightpanda:9222/").unwrap(),
        "ws://lightpanda:9222/"
    );
    assert!(endpoint("wss://lightpanda.internal/").is_ok());
    assert!(endpoint("http://lightpanda:9222").is_err());
}
