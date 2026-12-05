use super::*;

#[test]
fn a_command_is_supported_until_the_browser_says_otherwise() {
    let mut caps = Capabilities::default();
    assert!(caps.supports("Page.captureScreenshot"));
    caps.unsupported.insert("Page.captureScreenshot".into());
    assert!(!caps.supports("Page.captureScreenshot"));
    assert!(caps.supports("Runtime.evaluate"));
    assert_eq!(
        caps.unsupported().collect::<Vec<_>>(),
        ["Page.captureScreenshot"]
    );
}
