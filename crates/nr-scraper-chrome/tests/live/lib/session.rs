//! Live check of a session-only step against a real Chrome and the bench origin.

use std::sync::Arc;
use std::time::Duration;

use nr_scraper::ScrapeEngine;
use nr_scraper::interfaces::bundle::SessionCapture;
use nr_scraper::interfaces::tool::Source;
use nr_scraper::interfaces::{EngineNotes, FetchContext, Traffic};
use nr_scraper::judge::{Judge, Limits};
use nr_shared::model::ScrapeJob;
use tokio::time::Instant;

use super::smoke::{body_text, engine_with};

const PAGE: &str = "http://nr-bench-origin/nr-shell/session.html";

fn seeded() -> Judge {
    Judge::new(
        nr_shared::seed::Held::new(nr_testing::judge::compiled(
            &[nr_testing::judge::base_dir()],
        )),
        Limits::default(),
        Arc::new(nr_testing::site::base_rules()),
        nr_shared::time::Clock::Wall,
    )
}

/// A step for the session of `url` alone, as a background step is set.
fn session_step(url: &str) -> FetchContext {
    let job: ScrapeJob = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "session", "loads": "least", "url": url,
        "site": {"origin": url, "template": null}, "proxy": null, "route": {"state": "new"}, "capture_session": true,
        "session_keep_ms": 345_600_000, "actions": [], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    FetchContext {
        job,
        session: None,
        claimed_at_ms: 0,
        clock: nr_shared::time::Clock::Wall,
        files: Vec::new(),
        deadline: Instant::now() + Duration::from_secs(60),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

#[tokio::test]
#[ignore = "needs a browser and the bench origin"]
async fn chrome_session() {
    let source = match std::env::var("NR_CHROME_SESSION_CONNECT") {
        Ok(url) => Source::Connect(url),
        Err(_) => Source::executable(
            std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE"),
        ),
    };
    let engine = engine_with(source, seeded(), nr_scraper::actions::Programs::default());
    let ctx = session_step(PAGE);
    let page = engine
        .fetch(&ctx)
        .await
        .unwrap_or_else(|err| panic!("the step failed: {}", nr_shared::error::chain(&err)));
    println!("SESSION requests {:?}", ctx.notes.noted().requests);
    let (mut page, html) = body_text(page).await;
    assert_eq!(page.status, 200);
    assert!(html.contains("session page parsed"), "{html}");
    let SessionCapture { state, .. } = page
        .session
        .take()
        .expect("a capture was asked")
        .expect("captured");
    let cookies: Vec<&str> = state.cookies.iter().map(|c| c.name.as_str()).collect();
    println!("SESSION captured cookies {cookies:?}");
    assert!(cookies.contains(&"nr_session"), "{cookies:?}");
    engine.shutdown().await;
}

/// A session step loads the least: of `earn.html`'s style sheet, script, XHR and frame from each
/// of four other hosts, it sends the made-up vendor's (declared by the development judge seed
/// set), its sister site's by brand and the made-up shared hosting's (listed by that set), and
/// withholds another site's (nr-bench-frame), counted with its host.
#[tokio::test]
#[ignore = "needs a browser and the bench origin"]
async fn chrome_session_sends_only_its_own_site_and_its_vendors() {
    let source = match std::env::var("NR_CHROME_SESSION_CONNECT") {
        Ok(url) => Source::Connect(url),
        Err(_) => Source::executable(
            std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE"),
        ),
    };
    let bench = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../nr-scraper/tests/fixtures/judge/bench-origin");
    let judge = Judge::new(
        nr_shared::seed::Held::new(nr_testing::judge::compiled(&[
            nr_testing::judge::base_dir(),
            bench,
        ])),
        Limits::default(),
        Arc::new(nr_testing::site::base_rules()),
        nr_shared::time::Clock::Wall,
    );
    let engine = engine_with(source, judge, nr_scraper::actions::Programs::default());
    let ctx = session_step("http://nr-bench-origin/nr-shell/earn.html");
    let page = engine
        .fetch(&ctx)
        .await
        .unwrap_or_else(|err| panic!("the step failed: {}", nr_shared::error::chain(&err)));
    let requests = ctx.notes.noted().requests;
    println!("EARN requests {requests:?}");
    let (page, html) = body_text(page).await;
    assert_eq!(page.status, 200);
    assert!(html.contains("earn page parsed"), "{html}");
    for host in [
        "nr-bench-vendor",
        "nr-bench-origin-static",
        "assets.nr-bench-hosting",
    ] {
        for line in [
            format!("style {host}"),
            format!("script {host}"),
            format!("xhr {host} 200"),
        ] {
            assert!(html.contains(&line), "{line}: {html}");
        }
    }
    for line in [
        "style nr-bench-frame",
        "script nr-bench-frame",
        "xhr nr-bench-frame 200",
    ] {
        assert!(!html.contains(line), "{line}: {html}");
    }
    assert!(html.contains("xhr nr-bench-frame refused"), "{html}");
    // Its style sheet, script, XHR and frame: withheld, and counted.
    let requests = requests.expect("the step counts its requests");
    assert_eq!(requests.other_site, 4, "{requests:?}");
    assert_eq!(
        requests.other_site_hosts,
        ["nr-bench-frame"],
        "{requests:?}"
    );
    engine.shutdown().await;
}
