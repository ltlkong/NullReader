//! Live readiness check against a real Chrome and the bench origin.

use std::sync::Arc;
use std::time::Duration;

use nr_scraper::ScrapeEngine;
use nr_scraper::interfaces::tool::Source;
use nr_scraper::judge::{Judge, Limits};
use tokio::time::Instant;

use super::smoke::{body_text, context, engine_with};

const ORIGIN: &str = "http://nr-bench-origin";

/// A judge by the seed sets in `dirs`, in order.
fn seeded_by(dirs: &[std::path::PathBuf]) -> Judge {
    Judge::new(
        nr_shared::seed::Held::new(nr_testing::judge::compiled(dirs)),
        Limits::default(),
        Arc::new(nr_testing::site::base_rules()),
        nr_shared::time::Clock::Wall,
    )
}

fn seeded() -> Judge {
    seeded_by(&[nr_testing::judge::base_dir()])
}

/// The browser the test drives: one already running, else the executable started.
fn source() -> Source {
    match std::env::var("NR_CHROME_READY_CONNECT") {
        Ok(url) => Source::Connect(url),
        Err(_) => Source::executable(
            std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE"),
        ),
    }
}

#[tokio::test]
#[ignore = "needs a browser and the bench origin"]
async fn chrome_ready() {
    let engine = engine_with(source(), seeded(), nr_scraper::actions::Programs::default());
    // Each fixture with how long after its commit it is first at rest at the soonest (`None`:
    // never, it fails at its time), and what the page delivered shows.
    let fixtures: &[(&str, Option<u64>, Option<&str>)] = &[
        ("/nr-shell/index.html", Some(0), None),
        ("/page.html", Some(0), None),
        ("/ready/late-script.html", Some(2000), None),
        ("/ready/late-xhr.html", Some(1500), None),
        // Its listings come 3 s after they were asked. A laid-out page's loader holds it only
        // once the walk brought it back: it is first at rest once the request's time is up (2 s,
        // `quiet_ms`), then walked, its spinner brought back and waited on until they came.
        ("/ready/loader.html", Some(2000), Some("The fifth listing")),
        ("/ready/poller.html", Some(0), None),
        ("/ready/pings.html", Some(0), None),
        ("/ready/blank.html", Some(1200), None),
        ("/ready/stuck.html", None, None),
        // Its content slotted into a wrapper in a shadow tree, shown; hidden by its own styles,
        // blank until the page is quiet (what a renderer's probe reads as a browser draws it).
        ("/ready/slotted.html", Some(0), Some("Slotted into the app")),
        ("/ready/slotted-hidden.html", Some(1500), None),
    ];
    for (path, whole, shows) in fixtures {
        let url = format!("{ORIGIN}{path}");
        let ctx = context(&url, None, false, Vec::new());
        let started = Instant::now();
        let fetched = engine.fetch(&ctx).await;
        let took = started.elapsed();
        let times = ctx.notes.noted().page;
        let ms = |d: Option<Duration>| d.map_or(-1, |d| d.as_millis() as i64);
        println!(
            "READY {path:24} took {:>5} commit {:>5} dcl {:>5} ready {:>5} (from commit {:>5}) ready_held_by {:?} {}",
            took.as_millis(),
            ms(times.committed),
            ms(times.dom_content_loaded),
            ms(times.ready),
            ms(times.ready) - ms(times.committed),
            times.ready_held_by,
            fetched
                .as_ref()
                .err()
                .map_or("ok".into(), ToString::to_string),
        );
        match (fetched, whole) {
            (Ok(page), Some(whole)) => {
                let ready = times.ready.unwrap() - times.committed.unwrap();
                assert!(
                    ready >= Duration::from_millis(*whole),
                    "{path} ready before it was whole"
                );
                let (mut page, html) = body_text(page).await;
                assert!(!html.is_empty());
                if let Some(shows) = shows {
                    assert!(html.contains(shows), "{path} delivered without `{shows}`");
                }
                page.release.take().unwrap().finish(true);
            }
            (Err(err), None) => {
                assert!(err.to_string().contains("still incomplete"), "{err}");
            }
            (got, whole) => panic!("{path}: {:?} (whole at {whole:?})", got.err()),
        }
    }
    // The probe is not seen by the page it watches.
    let url = format!("{ORIGIN}/nr-shell/detect.html");
    let ctx = context(&url, None, false, Vec::new());
    let (_, html) = body_text(engine.fetch(&ctx).await.unwrap()).await;
    let seen = html
        .split("<pre id=\"det\">")
        .nth(1)
        .and_then(|rest| rest.split("</pre>").next())
        .expect("the page shows what it saw");
    let seen: serde_json::Value = serde_json::from_str(&seen.replace("&quot;", "\"")).unwrap();
    println!("DETECT {seen}");
    assert_eq!(seen["nrProbeSeenByMainWorld"], "undefined");
    assert_eq!(seen["mainWorldCalls"], serde_json::json!([]));
    // A page is handed over with its frames read into it.
    let url = format!("{ORIGIN}/nr-shell/framed.html");
    let ctx = context(&url, None, false, Vec::new());
    let (_, html) = body_text(engine.fetch(&ctx).await.unwrap()).await;
    for holds in [
        "Read our reviews on the bench",
        "A frame in the frame",
        "<base href=&quot;http://nr-bench-frame/nr-shell/framed-widget.html&quot;>",
    ] {
        assert!(
            html.contains(holds),
            "framed.html delivered without `{holds}`"
        );
    }
    engine.shutdown().await;
}

/// `/nr-shell/media.html`: the segment its player asks for by XHR, a data request, is named as
/// media by the development stack's set.
#[tokio::test]
#[ignore = "needs a browser and the bench origin"]
async fn chrome_ready_left_behind() {
    let bench = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../nr-scraper/tests/fixtures/judge/bench-origin");
    let judge = seeded_by(&[nr_testing::judge::base_dir(), bench]);
    let engine = engine_with(source(), judge, nr_scraper::actions::Programs::default());
    let url = format!("{ORIGIN}/nr-shell/media.html");
    let ctx = context(&url, None, false, Vec::new());
    let page = engine
        .fetch(&ctx)
        .await
        .unwrap_or_else(|err| panic!("the page failed: {}", nr_shared::error::chain(&err)));
    let noted = ctx.notes.noted();
    let times = noted.page;
    let requests = noted.requests.expect("counted");
    let ready = times.ready.unwrap() - times.committed.unwrap();
    println!(
        "LEFT BEHIND ready {} ms from commit, ready_held_by {:?}, requests {requests:?}",
        ready.as_millis(),
        times.ready_held_by,
    );
    assert!(requests.blocked >= 1, "the segment failed: {requests:?}");
    assert!(
        ready < Duration::from_secs(10),
        "held by the placeholder until the comments came: {ready:?}"
    );
    let (mut page, html) = body_text(page).await;
    assert!(html.contains("segment failed"), "{html}");
    assert!(
        html.contains("id=\"player\""),
        "the placeholder stays: {html}"
    );
    page.release.take().unwrap().finish(false);
    engine.shutdown().await;
}

/// `/nr-shell/long.html`: drawn by its own script at its parse, about 4 MiB of HTML, some 2,000 of
/// its elements past the first 2 MiB.
#[tokio::test]
#[ignore = "needs a browser and the bench origin"]
async fn chrome_ready_past_the_parse_bound() {
    let judge = nr_testing::judge::layered(&[(
        "rules.yaml",
        "- id: bench-shows-nothing\n  means: incomplete\n  \
         when: [xpath: \"shown-length(/html/body) = 0\"]\n",
    )]);
    let engine = engine_with(source(), judge, nr_scraper::actions::Programs::default());
    let url = format!("{ORIGIN}/nr-shell/long.html");
    let ctx = context(&url, None, false, Vec::new());
    let page = engine
        .fetch(&ctx)
        .await
        .unwrap_or_else(|err| panic!("the page failed: {}", nr_shared::error::chain(&err)));
    let times = ctx.notes.noted().page;
    let (mut page, html) = body_text(page).await;
    println!(
        "PAST THE BOUND {} bytes, ready_held_by {:?}",
        html.len(),
        times.ready_held_by
    );
    assert!(
        html.len() > Limits::default().inspect_max_bytes,
        "the page is longer than the judge parses: {} bytes",
        html.len()
    );
    assert!(html.contains("id=\"last\""), "the page is whole");
    page.release.take().unwrap().finish(false);
    engine.shutdown().await;
}
