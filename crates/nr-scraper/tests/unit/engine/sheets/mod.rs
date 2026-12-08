use std::sync::Mutex;
use std::time::Duration;

use http::HeaderMap;

use super::*;
use crate::interfaces::{EngineNotes, Traffic};
use crate::judge::{Ended, RequestKind};

/// A step's context, its deadline `secs` away.
fn ctx(secs: u64) -> FetchContext {
    let job = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page",
        "loads": "whole", "url": "https://a.com/x", "site": {"origin": "https://a.com", "template": null},
        "proxy": null, "route": {"state": "new"}, "capture_session": false, "actions": [],
        "sheets": true, "deadline_at_ms": 0, "country": "US",
        "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    FetchContext {
        job,
        session: None,
        claimed_at_ms: 0,
        clock: nr_shared::time::Clock::simulated(0),
        files: Vec::new(),
        deadline: tokio::time::Instant::now() + Duration::from_secs(secs),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

/// A page linking to `hrefs` as style sheets.
fn page(hrefs: &[&str]) -> Bytes {
    let links = hrefs.iter().fold(String::new(), |mut links, href| {
        links.push_str(&format!(r#"<link rel="stylesheet" href="{href}">"#));
        links
    });
    Bytes::from(format!(
        "<html><head>{links}</head><body><p>x</p></body></html>"
    ))
}

/// Sheets by their addresses: a body, why one is not had, or none (never answered).
#[derive(Default)]
struct Source {
    sheets: HashMap<String, Result<Bytes, String>>,
    asked: Mutex<Vec<String>>,
}

impl Source {
    fn with(mut self, url: &str, sheet: Result<&str, &str>) -> Self {
        self.sheets.insert(
            url.to_string(),
            sheet
                .map(|body| Bytes::from(body.to_string()))
                .map_err(str::to_string),
        );
        self
    }
}

#[async_trait]
impl SheetSource for Source {
    async fn get(&self, url: &Url, most: usize) -> Result<Bytes, String> {
        self.asked.lock().unwrap().push(url.to_string());
        match self.sheets.get(url.as_str()) {
            Some(Ok(body)) => within(body.clone(), most),
            Some(Err(why)) => Err(why.clone()),
            None => std::future::pending().await,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn reads_the_sheets_the_page_links_to_in_its_order_each_one_left_out_noted() {
    let ctx = ctx(30);
    let source = Source::default()
        .with("https://a.com/a.css", Ok("p{color:red}"))
        .with("https://cdn.a.com/b.css", Ok("h1{color:blue}"))
        .with("https://a.com/gone.css", Err("answered 404"));
    let html = page(&[
        "/a.css",
        "/gone.css",
        "https://cdn.a.com/b.css",
        "/a.css#again",
    ]);
    let sheets = read(&ctx, html, None, "https://a.com/x", &source).await;
    let urls: Vec<&str> = sheets.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(urls, ["https://a.com/a.css", "https://cdn.a.com/b.css"]);
    assert_eq!(sheets[0].body, "p{color:red}");
    // The same sheet linked twice is read once.
    assert_eq!(source.asked.lock().unwrap().len(), 3);
    assert_eq!(
        ctx.notes.noted().notes,
        ["style sheet https://a.com/gone.css left out: answered 404"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_sheet_not_read_by_the_deadline_is_left_out_and_the_rest_delivered() {
    let ctx = ctx(30);
    let source = Source::default().with("https://a.com/a.css", Ok("p{color:red}"));
    let html = page(&["/a.css", "/slow.css"]);
    let started = tokio::time::Instant::now();
    let sheets = read(&ctx, html, None, "https://a.com/x", &source).await;
    assert_eq!(sheets.len(), 1);
    // Bounded by the time the step has to read its page, not by a wait of its own.
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(
        ctx.notes.noted().notes,
        ["style sheet https://a.com/slow.css left out: not read by the step's deadline"]
    );
}

#[tokio::test(start_paused = true)]
async fn at_most_the_first_sheets_and_bytes_a_step_reads_are_read() {
    let ctx = ctx(30);
    let hrefs: Vec<String> = (0..=MOST_SHEETS).map(|i| format!("/{i}.css")).collect();
    let mut source = Source::default();
    for href in &hrefs {
        source = source.with(&format!("https://a.com{href}"), Ok("p{}"));
    }
    let refs: Vec<&str> = hrefs.iter().map(String::as_str).collect();
    let sheets = read(&ctx, page(&refs), None, "https://a.com/x", &source).await;
    assert_eq!(sheets.len(), MOST_SHEETS);
    assert_eq!(
        ctx.notes.noted().notes,
        [format!(
            "style sheet https://a.com/{MOST_SHEETS}.css left out: past the {MOST_SHEETS} sheets a step reads"
        )]
    );

    // A sheet past the bytes left, in the page's order, is left out; a smaller one after it fits.
    let ctx = self::ctx(30);
    let big = "a".repeat(MOST_SHEET_BYTES - 10);
    let source = Source::default()
        .with("https://a.com/big.css", Ok(&big))
        .with("https://a.com/more.css", Ok(&"b".repeat(20)))
        .with("https://a.com/small.css", Ok("p{}"));
    let html = page(&["/big.css", "/more.css", "/small.css"]);
    let sheets = read(&ctx, html, None, "https://a.com/x", &source).await;
    let urls: Vec<&str> = sheets.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(urls, ["https://a.com/big.css", "https://a.com/small.css"]);
    assert_eq!(
        ctx.notes.noted().notes,
        [format!(
            "style sheet https://a.com/more.css left out: past the {MOST_SHEET_BYTES} bytes of sheets a step reads"
        )]
    );
}

#[test]
fn what_the_page_loaded_of_its_sheets_is_told_by_its_events() {
    let sent = |id: &str, url: &str, kind| PageEvent::RequestSent {
        id: id.into(),
        url: url.into(),
        kind,
        headers: HeaderMap::new(),
        document: None,
        listing: crate::judge::Listing::Clear,
    };
    let ended = |id: &str, ended| PageEvent::RequestEnded {
        id: id.into(),
        ended,
    };
    let mut css = HeaderMap::new();
    css.insert("content-type", "text/css".parse().unwrap());
    let mut sheets = LoadedSheets::default();
    for event in [
        sent("1", "https://a.com/a.css", RequestKind::Style),
        sent("2", "https://a.com/b.css", RequestKind::Style),
        sent("3", "https://a.com/c.css", RequestKind::Style),
        sent("4", "https://a.com/d.css", RequestKind::Style),
        sent("5", "https://a.com/s.js", RequestKind::Script),
        ended(
            "1",
            Ended {
                headers: css.clone(),
                body: Some(Bytes::from_static(b"p{}")),
                ..Ended::answered(200)
            },
        ),
        ended("2", Ended::answered(200)),
        ended("3", Ended::answered(404)),
        ended("4", Ended::failed(false)),
        ended("5", Ended::answered(200)),
    ] {
        sheets.event(&event);
    }
    let loaded = sheets.loaded();
    assert_eq!(
        loaded.get("https://a.com/a.css"),
        Some(&Loaded::Body {
            headers: css.clone(),
            body: Bytes::from_static(b"p{}")
        })
    );
    // What a load brought with its body in hand, as the request policy gives it again.
    assert_eq!(
        sheets.body("https://a.com/a.css"),
        Some((&css, &Bytes::from_static(b"p{}")))
    );
    for held_or_failed in ["https://a.com/b.css", "https://a.com/c.css"] {
        assert_eq!(sheets.body(held_or_failed), None);
    }
    assert_eq!(
        loaded.get("https://a.com/b.css"),
        Some(&Loaded::Held("2".into()))
    );
    assert!(matches!(
        loaded.get("https://a.com/c.css"),
        Some(Loaded::Failed(_))
    ));
    assert!(matches!(
        loaded.get("https://a.com/d.css"),
        Some(Loaded::Failed(_))
    ));
    assert_eq!(loaded.len(), 4, "a script is no sheet");

    // Another document begins anew.
    sheets.event(&PageEvent::Committed {
        url: "https://a.com/y".into(),
        error_page: false,
    });
    assert!(sheets.loaded().is_empty());
}
