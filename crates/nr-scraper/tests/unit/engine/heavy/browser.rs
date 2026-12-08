use super::*;

#[test]
fn pages_refuse_bad_certificates() {
    assert_eq!(
        settings(),
        Settings {
            ignore_certificate_errors: false,
            world: "nr".into(),
        }
    );
}

/// A browser closed at shutdown is reached or launched no more: a start-up's connection that comes
/// after it is refused.
#[tokio::test]
async fn a_closed_browser_is_reached_no_more() {
    let browser = HeavyBrowser::new(
        BrowserConfig {
            source: Source::Connect("http://127.0.0.1:9222".into()),
            launch: cdp_pilot::LaunchSettings {
                launcher: None,
                headless: true,
                no_sandbox: false,
            },
        },
        Build::with_switches(Vec::new()),
        Window::sized(1280, 800),
        Arc::new(|_| {}),
    );
    browser.close().await;
    let err = browser.connect().await.unwrap_err();
    assert!(
        nr_shared::error::chain(&err)
            .to_string()
            .contains("the browser was closed"),
        "{err:?}"
    );
}
