use super::*;

#[test]
fn the_advertised_path_is_taken_on_the_address_reached() {
    assert_eq!(
        rebase(
            "ws://0.0.0.0:9222/devtools/browser/abc",
            "http://renderer:9222"
        )
        .unwrap(),
        "ws://renderer:9222/devtools/browser/abc"
    );
    assert_eq!(
        rebase(
            "ws://127.0.0.1:9222/devtools/browser/abc",
            "https://renderer.internal/"
        )
        .unwrap(),
        "wss://renderer.internal/devtools/browser/abc"
    );
    assert!(rebase("ws://x/devtools", "renderer").is_err());
}
