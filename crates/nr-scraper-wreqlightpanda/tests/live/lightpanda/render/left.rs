//! A renderer tab whose connection was lost under its page: Lightpanda holds one context a
//! connection, which goes with it, so the tab is given back at once.

use nr_scraper::engine::light::Renderer;
use nr_testing::light::{Cuttable, nowhere};

use super::*;

#[tokio::test]
#[ignore = "needs a running Lightpanda"]
async fn tabs_whose_connection_was_lost_are_given_back_at_once() {
    let cdp_url = std::env::var("NR_LIGHTPANDA_SMOKE_CDP").expect("NR_LIGHTPANDA_SMOKE_CDP");
    let logs = nr_testing::logs::debugs();
    let (authority, path) = cdp_url
        .trim_start_matches("ws://")
        .split_once('/')
        .unwrap_or((cdp_url.as_str(), ""));
    let relay = Cuttable::to(authority.to_string()).await;
    let lightpanda = renderer(&format!("ws://{}/{path}", relay.address), 2);
    // No page is sent anywhere.
    let open = nowhere;
    let first = lightpanda.open(open()).await.unwrap();
    let second = lightpanda.open(open()).await.unwrap();
    // The connections are lost under both pages: their contexts went with them.
    relay.cut();
    first.close().await;
    second.close().await;
    let third = lightpanda.open(open()).await.expect("a tab came back");
    third.close().await;
    let lines = logs.lines();
    assert!(
        lines.iter().any(|l| l.contains("was not disposed")),
        "the connections were lost under the pages: {lines:#?}"
    );
    assert!(!lines.iter().any(|l| l.contains("retired")), "{lines:#?}");
}
