//! Live light-readiness check against Lightpanda and the bench origin, using
//! a config file (`NR_LIGHT_READY_CONFIG`) that can reach the renderer and
//! the bench origin:
//!
//! `NR_LIGHT_READY_CONFIG=...
//! cargo test -p nr-scraper-wreqlightpanda --lib -- --ignored wreqlightpanda_ready --nocapture`
//!
//! A page that becomes whole must be delivered no sooner than it is whole.

use std::time::Duration;

use nr_scraper::ScrapeEngine;
use nr_scraper::interfaces::{EngineNotes, FetchContext, Traffic};
use nr_shared::model::ScrapeJob;
use nr_testing::engine::Equipped;
use tokio::time::Instant;

use crate::*;

const ORIGIN: &str = "http://nr-bench-origin";

/// A fixture: its path, how long after its commit it is whole, how long after it is ready at the
/// latest, and what it holds then.
type Fixture = (&'static str, Option<u64>, Option<u64>, Option<&'static str>);

fn engine(config: &str) -> Equipped<LightEngine> {
    let file = ConfigFile::read(config).unwrap();
    let http = WreqClient::new().unwrap();
    let lightpanda = file
        .optional_section::<crate::lightpanda::Config>()
        .unwrap()
        .expect("a lightpanda section");
    let sampler = nr_shared::machine::Machine::of(1 << 30, 4)
        .sampler()
        .unwrap();
    let renderer =
        Box::new(LightRenderer::new(Lightpanda::new(lightpanda), &sampler)) as Box<dyn Renderer>;
    let sizes = nr_scraper::LightSizes {
        steps: nr_testing::machine::places(8),
        warm_origins: 1 << 20,
    };
    let engine = LightEngine::new(
        http,
        Some(renderer),
        LightConfig::load(&file).unwrap(),
        sizes,
    )
    .unwrap();
    Equipped::new(
        engine,
        nr_testing::judge::base(),
        nr_scraper::actions::Programs::default(),
    )
}

fn context(url: &str) -> FetchContext {
    let job: ScrapeJob = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole", "url": url,
        "site": {"origin": ORIGIN, "template": null}, "proxy": null, "route": {"state": "new"},
        "capture_session": false, "actions": [], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    FetchContext {
        job,
        session: None,
        claimed_at_ms: 0,
        files: Vec::new(),
        deadline: Instant::now() + Duration::from_secs(60),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

#[tokio::test]
#[ignore = "needs Lightpanda and the bench origin"]
async fn wreqlightpanda_ready() {
    // What the engine logs, as `RUST_LOG` names it.
    nr_shared::telemetry::init(
        "wreqlightpanda-ready",
        nr_shared::telemetry::LogFormat::Text,
    );
    let config = std::env::var("NR_LIGHT_READY_CONFIG").expect("NR_LIGHT_READY_CONFIG");
    let engine = engine(&config);
    // The late data is ready well before the time a request is given (2 s at least) past its reply.
    let fixtures: &[Fixture] = &[
        ("/nr-shell/index.html", Some(0), None, None),
        ("/nr-shell/kinds/index.html", Some(0), None, None),
        ("/nr-shell/scripts.html", Some(0), None, None),
        (
            "/nr-shell/idle.html",
            Some(0),
            None,
            Some("Step 5 of 5 came at an idle moment; no cancelled callback ran"),
        ),
        // Its element's focus redefined as React Aria does and assigned again as Zag does (StockX's
        // pages).
        (
            "/nr-shell/focus.html",
            Some(0),
            None,
            Some("The focus was redefined and assigned again"),
        ),
        // Its frames read into it: another site's, with the frame it holds.
        (
            "/nr-shell/framed.html",
            Some(0),
            None,
            Some("A frame in the frame"),
        ),
        ("/ready/late-script.html", Some(2000), None, None),
        ("/ready/late-xhr.html", Some(1500), Some(3000), None),
        ("/ready/loader.html", Some(3000), None, None),
        ("/ready/blank.html", Some(1200), None, None),
        ("/ready/pings.html", Some(0), None, None),
        ("/ready/stuck.html", None, None, None),
        // Each ends the page's activity as a browser's would.
        (
            "/ready/cross-site.html",
            Some(1500),
            Some(3000),
            Some("The first listing"),
        ),
        (
            "/ready/tiny.html",
            Some(1000),
            Some(2500),
            Some("The tiny reply came."),
        ),
        (
            "/ready/post.html",
            Some(1000),
            Some(2500),
            Some("The first listing"),
        ),
        (
            "/ready/beacon.html",
            Some(0),
            Some(1500),
            Some("The beacon went out."),
        ),
        ("/ready/never.html", Some(0), Some(3000), None),
    ];
    for (path, whole, latest, holds) in fixtures {
        let url = format!("{ORIGIN}{path}");
        let ctx = context(&url);
        let started = Instant::now();
        let fetched = engine.fetch(&ctx).await;
        let took = started.elapsed();
        let noted = ctx.notes.noted();
        let times = noted.page;
        let ms = |d: Option<Duration>| d.map_or(-1, |d| d.as_millis() as i64);
        println!(
            "READY {path:28} took {:>5} rendered {:>5} commit {:>5} dcl {:>5} ready {:>5} (from commit {:>5}) ready_held_by {:?} {}",
            took.as_millis(),
            noted.render_ms.map_or(-1, |r| r as i64),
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
        let Some(whole) = whole else {
            continue;
        };
        let page = fetched.unwrap_or_else(|err| {
            panic!("{path} not delivered: {}", nr_shared::error::chain(&err))
        });
        let (Some(ready), Some(committed)) = (times.ready, times.committed) else {
            panic!("{path} delivered with no time it was ready");
        };
        assert!(
            ready - committed >= Duration::from_millis(*whole),
            "{path} ready before it was whole"
        );
        if let Some(latest) = latest {
            assert!(
                ready - committed <= Duration::from_millis(*latest),
                "{path} ready later than {latest} ms after its commit"
            );
        }
        if let Some(holds) = holds {
            let html: String = page
                .judged
                .iter()
                .flat_map(|judged| &judged.held.chunks)
                .map(|chunk| String::from_utf8_lossy(chunk))
                .collect();
            assert!(html.contains(holds), "{path} delivered without `{holds}`");
        }
    }
    engine.shutdown().await;
}
