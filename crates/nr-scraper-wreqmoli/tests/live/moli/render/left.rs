//! A renderer tab whose connection was lost under its page: moli keeps the page's context past the
//! connection that made it, so the tab comes back once that context is disposed through the next.

use nr_scraper::engine::light::Renderer;
use nr_testing::light::{Cuttable, nowhere};

use super::*;

#[tokio::test]
#[ignore = "needs a running moli"]
async fn tabs_whose_connection_was_lost_come_back_once_their_contexts_are_disposed() {
    let cdp_url = std::env::var("NR_MOLI_SMOKE_CDP").expect("NR_MOLI_SMOKE_CDP");
    let logs = nr_testing::logs::debugs();
    let upstream = cdp_url
        .split_once("://")
        .map_or(cdp_url.as_str(), |(_, rest)| rest)
        .trim_end_matches('/')
        .to_string();
    let relay = Cuttable::to(upstream).await;
    // Two cores: two tabs at once, its load never measured.
    let moli = renderer(format!("http://{}", relay.address), 2);
    // No page is sent anywhere.
    let open = nowhere;
    let first = moli.open(open()).await.unwrap();
    let second = moli.open(open()).await.unwrap();
    let lost = moli.connection().get().await.unwrap().generation();
    // The connection is lost under both pages: neither context can be disposed through it.
    relay.cut();
    first.close().await;
    second.close().await;
    // Every tab was taken: the third has its place once a context left is disposed through the
    // next connection, before the capacity's first second could grow it.
    let third = moli.open(open()).await.expect("a tab came back");
    assert!(moli.connection().get().await.unwrap().generation() > lost);
    third.close().await;
    let lines = logs.lines();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("a renderer tab is given back: its context")),
        "{lines:#?}"
    );
    assert!(!lines.iter().any(|l| l.contains("retired")), "{lines:#?}");
}
