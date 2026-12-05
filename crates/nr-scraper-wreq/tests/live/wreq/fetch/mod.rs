//! The drift check against a browser running now, stock Chrome in a browser image.

use std::time::Duration;

use nr_scraper::engine::light::built_in_identity;
use nr_scraper::interfaces::bundle::BrowserIdentity;
use nr_scraper::net::capture::{Endpoint, Reply};
use serde_json::Value;

use super::wire::{Seen, answering_ok, ctx, light_request, url};

/// A navigation of the browser's to an origin that asked for every high-entropy hint
/// (`real_browser`).
const HINTED: &str = include_str!(
    "../../../../../../crates/nr-scraper/tests/fixtures/identity/chrome-158-linux/hinted-navigation.json"
);

/// The browser `NR_DRIFT_BROWSER` names loads the endpoint as an address typed in.
#[tokio::test]
#[ignore = "needs a browser: NR_DRIFT_BROWSER=<executable>"]
async fn real_browser() {
    let executable = std::env::var("NR_DRIFT_BROWSER").expect("NR_DRIFT_BROWSER");
    let hinted: Value = serde_json::from_str(HINTED).unwrap();
    let hints = hinted["accept_ch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h.as_str().unwrap())
        .collect::<Vec<_>>()
        .join(", ");
    let mut endpoint = Endpoint::start(move |_| Reply {
        headers: vec![
            ("accept-ch".into(), hints.clone()),
            ("content-type".into(), "text/html".into()),
        ],
        body: b"<script>if (location.pathname == '/') location.href = '/next'</script>".to_vec(),
    })
    .await
    .unwrap();
    let profile = tempfile::tempdir().unwrap();
    let mut browser = tokio::process::Command::new(executable)
        .arg(format!("--user-data-dir={}", profile.path().display()))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
            "--ignore-certificate-errors",
            "--lang=en-US",
        ])
        .arg(url(&endpoint))
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let wait = Duration::from_secs(60);
    let first = tokio::time::timeout(wait, endpoint.next())
        .await
        .unwrap()
        .unwrap();
    let next = tokio::time::timeout(wait, async {
        loop {
            let captured = endpoint.next().await.unwrap();
            if captured.request.path() == Some("/next") {
                return captured;
            }
        }
    })
    .await
    .unwrap();
    browser.kill().await.ok();

    let browser = Seen::of(&first);
    println!("browser: {browser:#?}");
    let identity: BrowserIdentity = (*built_in_identity()).clone();
    assert_eq!(browser.transport, identity.transport);
    let recorded: Vec<(String, String)> = identity
        .headers
        .iter()
        .filter(|(n, _)| n != "cookie")
        .cloned()
        .collect();
    assert_eq!(browser.headers, recorded);

    let port = format!(":{}/", endpoint.port);
    let next: Vec<(String, String)> = next
        .request
        .regular()
        .into_iter()
        .map(|(n, v)| (n, v.replace(&port, "/")))
        .collect();
    println!("hinted navigation: {next:#?}");
    let fixture: Vec<(String, String)> = serde_json::from_value(hinted["headers"].clone()).unwrap();
    assert_eq!(next, fixture);

    // This adaptor, for the same identity, against the same endpoint.
    let mut endpoint = answering_ok().await;
    let ctx = ctx(&url(&endpoint), None);
    let light = Seen::of(&light_request(&mut endpoint, &ctx).await);
    assert_eq!(light, browser);
}
