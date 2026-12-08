use std::time::Duration;

use futures::StreamExt;
use nr_scraper::engine::light::LightRenderer;
use nr_scraper::engine::light::{RenderRequest, Renderer};
use nr_scraper::engine::live::PageEvent;
use nr_testing::light::nowhere;
use tokio::time::Instant;

use super::*;

mod left;

/// A renderer on moli at `cdp_url`, of `tabs` tabs.
fn renderer(cdp_url: String, tabs: usize) -> LightRenderer {
    nr_testing::light::renderer(Moli::new(Config { cdp_url }), tabs)
}

/// The renderer's address and the relay's host as moli reaches it.
fn reached() -> (String, String) {
    (
        std::env::var("NR_MOLI_SMOKE_CDP").expect("NR_MOLI_SMOKE_CDP"),
        std::env::var("NR_MOLI_SMOKE_RELAY").expect("NR_MOLI_SMOKE_RELAY"),
    )
}

/// Live check against a running moli.
#[tokio::test]
#[ignore = "needs a running moli"]
async fn moli_smoke() {
    let cdp_url = std::env::var("NR_MOLI_SMOKE_CDP").expect("NR_MOLI_SMOKE_CDP");
    let moli = renderer(cdp_url, 2);
    let url = "data:text/html,<p id=x></p><script>\
               document.getElementById('x').textContent='built by script ' + typeof window.__nrMark</script>";
    // The page makes no request.
    let open = nowhere;
    let mut page = moli.open(open()).await.unwrap();
    page.add_world_script("globalThis.__nrMark = 1")
        .await
        .unwrap();
    let mut events = page.events().await.unwrap();
    page.goto(url, tokio::time::Instant::now() + Duration::from_secs(30))
        .await
        .unwrap();
    while let Some(event) = events.next().await {
        if matches!(event, PageEvent::DomContentLoaded) {
            break;
        }
    }
    let html = String::from_utf8_lossy(&page.html("null").await.unwrap().0).into_owned();
    println!("html={html}");
    assert!(html.contains("built by script undefined"), "{html}");
    assert_eq!(page.evaluate("typeof __nrMark").await.unwrap(), "number");
    page.close().await;
    verbs(&moli, open()).await;
    let first = moli.connection().get().await.unwrap().generation();
    moli.open(open()).await.unwrap().close().await;
    assert_eq!(moli.connection().get().await.unwrap().generation(), first);
}

/// What wakes the light engine's readiness in moli, the relay reached by moli as
/// `NR_MOLI_SMOKE_RELAY`.
#[tokio::test]
#[ignore = "needs a running moli"]
async fn moli_events() {
    let (cdp_url, host) = reached();
    nr_testing::light::events(&renderer(cdp_url, 1), &host).await;
}

/// A step's cookies as a page in moli sends them.
#[tokio::test]
#[ignore = "needs a running moli"]
async fn moli_cookies() {
    let (cdp_url, host) = reached();
    nr_testing::light::cookies(&renderer(cdp_url, 1), &host).await;
}

/// Each of the adaptor's operations on a page with a button, a field and a choice, and what it did,
/// printed.
async fn verbs(moli: &LightRenderer, open: RenderRequest<'_>) {
    let url = "data:text/html,<body style='height:5000px'>\
               <button id=b onclick=\"this.textContent='clicked'\">b</button>\
               <input id=i onkeydown=\"this.dataset.key=event.key\">\
               <select id=s onchange=\"this.dataset.chose=this.value\">\
               <option value=US>US</option><option value=DE>DE</option></select>\
               <script>setTimeout(()=>document.body.append(Object.assign(\
               document.createElement('p'),{id:'late'})),300)</script>";
    let mut page = moli.open(open).await.unwrap();
    let mut events = page.events().await.unwrap();
    page.goto(url, tokio::time::Instant::now() + Duration::from_secs(30))
        .await
        .unwrap();
    while let Some(event) = events.next().await {
        if matches!(event, PageEvent::DomContentLoaded) {
            break;
        }
    }
    let read = |what: &'static str| {
        let page = &page;
        async move { page.evaluate(what).await.unwrap() }
    };
    let until = Instant::now() + Duration::from_secs(5);
    println!("wait_for: {:?}", page.wait_for("#late", until).await);
    println!(
        "select: {:?} -> {}",
        page.select_option("#s", "DE").await,
        read("document.getElementById('s').dataset.chose ?? null").await
    );
    println!(
        "click: {:?} -> {}",
        page.pointer_down(10.0, 10.0).await,
        read("document.getElementById('b').textContent").await
    );
    println!(
        "press: {:?}",
        page.read("document.getElementById('i').focus(), true")
            .await
    );
    println!(
        "press: {:?} -> {}",
        page.press("Enter").await,
        read("document.getElementById('i').dataset.key ?? null").await
    );
    println!(
        "type: {:?} -> {}",
        page.type_text("ab").await,
        read("document.getElementById('i').value").await
    );
    println!("move: {:?}", page.pointer_move(10.0, 10.0).await);
    println!(
        "wheel: {:?} -> {}",
        page.wheel(100.0, 100.0, 0.0, 600.0).await,
        read("scrollY").await
    );
    println!(
        "box: {}",
        read("JSON.stringify(document.getElementById('b').getBoundingClientRect())").await
    );
    page.close().await;
}
