//! Live check against a real Chrome in the browser image.

#![expect(
    clippy::disallowed_methods,
    reason = "a live test, on a real browser's time: no scraper's path"
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cdp_pilot::{LaunchSettings, Window};
use nr_scraper::engine::ResourceStore;
use nr_scraper::engine::heavy::BrowserPage;
use nr_scraper::engine::heavy::{HeavyBrowser, SCREENSHOT};
use nr_scraper::interfaces::bundle::{SessionBundle, SessionCapture};
use nr_scraper::interfaces::tool::{BrowserConfig, PageSetup, Source};
use nr_scraper::interfaces::{EngineNotes, FetchContext, ScrapeError, Traffic};
use nr_scraper::net::capture::{Endpoint, Reply};
use nr_scraper::{HeavyEngine, HeavySizes, ScrapeEngine};
use nr_shared::model::{Action, Format, Route, ScrapeJob, WarmKey};
use nr_shared::resources::{ResourceHeadStore, entry_key};
use nr_shared::time::Clock;
use nr_testing::engine::{Equipped, MemoryBodies};
use nr_testing::light::IDENTITY;
use nr_testing::resources::MemoryResourceHeadStore;
use tokio::sync::Notify;
use tokio::time::Instant;

type ChromeEngine = Equipped<HeavyEngine<HeavyBrowser>>;

/// The zone every new page shows; not the container's (UTC).
const ZONE: &str = "Asia/Tokyo";

/// Every new page shows [`ZONE`], the way a real page setup would show the exit's zone.
struct Zone;

#[async_trait]
impl<P: BrowserPage> PageSetup<P> for Zone {
    async fn set_up(&self, page: &mut P, _: &FetchContext) -> Result<(), ScrapeError> {
        page.set_timezone(ZONE).await
    }
}

fn engine(executable: String) -> ChromeEngine {
    let cleaner = Arc::new(nr_testing::site::base_rules());
    engine_with(
        Source::executable(executable),
        nr_testing::judge::without_rules(cleaner),
        nr_scraper::actions::Programs::default(),
    )
}

/// The engine judging by `judge` and acting by `programs`.
pub(super) fn engine_with(
    source: Source,
    judge: nr_scraper::judge::Judge,
    programs: nr_scraper::actions::Programs,
) -> ChromeEngine {
    let heavy = HeavySizes {
        pages: nr_testing::machine::places(2),
        room: 6,
        steps: nr_testing::machine::places(4),
    };
    let engine = HeavyEngine::new(heavy, |on_lost| {
        HeavyBrowser::new(
            config(source),
            crate::launch::stock_chrome(),
            Window::sized(1280, 800),
            on_lost,
        )
    })
    .with_setup(Zone);
    Equipped::new(engine, judge, programs)
}

/// The program the browser is started through, if any.
fn launcher() -> Option<std::path::PathBuf> {
    std::env::var_os("NR_CHROME_SMOKE_LAUNCHER").map(Into::into)
}

fn config(source: Source) -> BrowserConfig {
    let launch = matches!(source, Source::Launch(_));
    BrowserConfig {
        source,
        launch: LaunchSettings {
            launcher: launcher().filter(|_| launch),
            headless: false,
            no_sandbox: false,
        },
    }
}

pub(super) fn context(
    url: &str,
    session: Option<Arc<SessionBundle>>,
    capture: bool,
    files: Vec<Format>,
) -> FetchContext {
    acting(url, session, capture, files, Vec::new())
}

fn acting(
    url: &str,
    session: Option<Arc<SessionBundle>>,
    capture: bool,
    files: Vec<Format>,
    actions: Vec<Action>,
) -> FetchContext {
    let job: ScrapeJob = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole", "url": url,
        "site": {"origin": url, "template": null}, "proxy": null, "route": {"state": "new"}, "capture_session": capture, "actions": actions, "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    FetchContext {
        job,
        session,
        claimed_at_ms: 0,
        clock: nr_shared::time::Clock::Wall,
        files,
        deadline: Instant::now() + Duration::from_secs(60),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

pub(super) async fn body_text(page: nr_scraper::FetchedPage) -> (nr_scraper::FetchedPage, String) {
    use futures::StreamExt;
    let mut page = page;
    let held = page.judged.take().expect("a page judged").held;
    let rest = std::mem::replace(&mut page.body, futures::stream::empty().boxed());
    let out = nr_scraper::engine::whole(held, rest).await.unwrap();
    (page, String::from_utf8_lossy(&out).into_owned())
}

/// Report success to the engine and wait for the page to be parked.
pub(super) async fn succeed(engine: &ChromeEngine, page: &mut nr_scraper::FetchedPage) {
    let before = engine.warm().len();
    page.release.take().expect("release hook").finish(true);
    // Parking runs in the engine's own task, which says nothing when done.
    let until = Instant::now() + Duration::from_secs(5);
    while engine.warm().len() == before && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(engine.warm().len() > before, "page was not parked");
}

const INDEX: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>smoke</title>\
<link rel=\"stylesheet\" href=\"/style.css\"></head>\
<body><div id=\"root\">no script ran</div><script src=\"/app.js\"></script></body></html>";

const APP: &str = "const returning = document.cookie.split('; ').includes('seen=1');\n\
document.getElementById('root').textContent = 'from network script ' + (returning ? 'returning' : 'new') + ' webdriver=' + navigator.webdriver + ' visits=' + (localStorage.getItem('visits') || 0);\n\
document.cookie = 'seen=1; path=/';\n\
localStorage.setItem('visits', String(Number(localStorage.getItem('visits') || 0) + 1));\n";

const STYLE: &str = "body { font-family: sans-serif; }\n";

/// Watches its visitor (see the module's comment); `#det` shows what it saw.
const DETECT: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>detect</title><script>
(function () {
  const det = { tz: Intl.DateTimeFormat().resolvedOptions().timeZone, mainWorldCalls: [],
    stackHits: 0, proxyHits: 0, moves: 0, click: null, keys: 0, typed: '', wheel: 0, frame: null };
  const rec = (name) => det.mainWorldCalls.push(name);
  const hookGetter = (proto, prop) => { const d = Object.getOwnPropertyDescriptor(proto, prop);
    Object.defineProperty(proto, prop, { configurable: true, get() { rec(prop); return d.get.call(this); }, set: d.set }); };
  const hookFn = (proto, prop) => { const f = proto[prop];
    proto[prop] = function () { rec(prop); return f.apply(this, arguments); }; };
  hookGetter(Element.prototype, 'outerHTML');
  hookFn(XMLSerializer.prototype, 'serializeToString');
  hookFn(Document.prototype, 'querySelector');
  hookFn(Element.prototype, 'getBoundingClientRect');
  hookFn(Element.prototype, 'scrollIntoViewIfNeeded');
  hookFn(window, 'scrollTo');
  // Read only by an inspector with Runtime enabled.
  const traps = () => {
    const e = new Error('probe');
    Object.defineProperty(e, 'stack', { configurable: true, get() { det.stackHits++; return 'x'; } });
    console.debug(e);
    console.debug(new Proxy({}, { ownKeys(t) { det.proxyHits++; return Reflect.ownKeys(t); } }));
  };
  addEventListener('mousemove', (e) => { if (e.isTrusted) det.moves++; }, true);
  addEventListener('keydown', (e) => { if (e.isTrusted) det.keys++; }, true);
  addEventListener('input', (e) => { det.typed = e.target.value; }, true);
  addEventListener('wheel', (e) => { if (e.isTrusted) det.wheel++; }, true);
  addEventListener('message', (e) => { det.frame = e.data; });
  addEventListener('DOMContentLoaded', () => {
    document.getElementById('btn').addEventListener('click', (e) => { det.click = e.isTrusted; });
    const frame = document.createElement('iframe');
    frame.src = 'http://localhost:' + location.port + '/frame.html';
    document.body.appendChild(frame);
  });
  setInterval(() => { traps(); document.getElementById('det').textContent = JSON.stringify(det); }, 50);
})();
</script></head><body><button id="btn">press</button> <input id="box"><pre id="det"></pre>
<div style="height:6000px"></div></body></html>"#;

/// The cross-site iframe of `detect.html`.
const FRAME: &str = r#"<!doctype html><html><head><meta charset="utf-8"></head><body><script>
const tzAtStart = Intl.DateTimeFormat().resolvedOptions().timeZone;
let stackHits = 0;
const report = () => {
  const e = new Error('probe');
  Object.defineProperty(e, 'stack', { configurable: true, get() { stackHits++; return 'x'; } });
  console.debug(e);
  parent.postMessage({ tzAtStart, tz: Intl.DateTimeFormat().resolvedOptions().timeZone, stackHits }, '*');
};
report();
setInterval(report, 100);
</script></body></html>"#;

/// A consent platform's notice over a page that shows nothing else.
const CONSENT: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>news</title></head>
<body><div id="didomi-host"><div id="didomi-popup" role="dialog" aria-modal="true">
<p>We and our partners store and access information on your device to measure and improve this site.</p>
<button id="didomi-notice-agree-button">Agree and close</button></div></div>
<script>
document.getElementById('didomi-notice-agree-button').addEventListener('click', (e) => {
  if (!e.isTrusted) return;
  document.getElementById('didomi-host').remove();
  const article = document.createElement('article');
  article.innerHTML = '<h1>The article behind the notice</h1>' +
    '<p>Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.</p>'.repeat(30);
  document.body.append(article);
});
</script></body></html>"#;

/// Never loads: its script is never answered (the request is announced).
const HANG: &str =
    "<!doctype html><html><body><p>hanging</p><script src=\"/never.js\"></script></body></html>";

/// A script whose address names its content, kept a year by any cache.
const STORED: &str = "<!doctype html><html><head><meta charset=\"utf-8\"><title>stored</title>\
<script src=\"/static/app.3f2a9c1b.js\"></script></head>\
<body><div id=\"out\">no script ran</div></body></html>";

const STORED_APP: &str = "document.addEventListener('DOMContentLoaded', () => {\n\
  document.getElementById('out').textContent = 'from the stored script';\n\
});\n";

/// What `detect.html` shows in `#det`.
fn detected(html: &str) -> serde_json::Value {
    let start = html.find("<pre id=\"det\">").expect("#det") + "<pre id=\"det\">".len();
    let text = &html[start..start + html[start..].find("</pre>").expect("</pre>")];
    let text = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{e}: {text}"))
}

/// Serve the fixture on a loopback port.
async fn fixture() -> (String, Arc<Notify>) {
    use axum::Router;
    use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
    use axum::routing::get;
    let never = Arc::new(Notify::new());
    let asked = never.clone();
    let app = Router::new()
        .route(
            "/index.html",
            get(|| async { ([(CONTENT_TYPE, "text/html")], INDEX) }),
        )
        .route(
            "/app.js",
            get(|| async { ([(CONTENT_TYPE, "application/javascript")], APP) }),
        )
        .route(
            "/style.css",
            get(|| async { ([(CONTENT_TYPE, "text/css")], STYLE) }),
        )
        .route(
            "/detect.html",
            get(|| async { ([(CONTENT_TYPE, "text/html")], DETECT) }),
        )
        .route(
            "/frame.html",
            get(|| async { ([(CONTENT_TYPE, "text/html")], FRAME) }),
        )
        .route(
            "/consent.html",
            get(|| async { ([(CONTENT_TYPE, "text/html")], CONSENT) }),
        )
        .route(
            "/stored.html",
            get(|| async { ([(CONTENT_TYPE, "text/html")], STORED) }),
        )
        .route(
            "/static/app.3f2a9c1b.js",
            get(|| async {
                (
                    [
                        (CONTENT_TYPE, "text/javascript"),
                        (CACHE_CONTROL, "public, max-age=31536000"),
                    ],
                    STORED_APP,
                )
            }),
        )
        .route(
            "/hang.html",
            get(|| async { ([(CONTENT_TYPE, "text/html")], HANG) }),
        )
        .route(
            "/never.js",
            get(move || {
                asked.notify_one();
                std::future::pending::<&'static str>()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, never)
}

#[tokio::test]
#[ignore = "needs a browser executable"]
async fn chrome_smoke() {
    let exe = std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE");
    let (base, _) = fixture().await;
    let url = format!("{base}/index.html");
    let engine = engine(exe);

    // 0. Start the browser on another origin, so timings below compare
    // fresh context vs parked page and not browser launch.
    let other = url.replace("127.0.0.1", "localhost");
    let started = Instant::now();
    let page = engine
        .fetch(&context(&other, None, false, Vec::new()))
        .await
        .unwrap();
    println!("run 0 (launch + fresh context) in {:?}", started.elapsed());
    drop(page);

    // 1. Fresh context: screenshot + session capture, then parked.
    let started = Instant::now();
    let page = engine
        .fetch(&context(&url, None, true, vec![SCREENSHOT.format]))
        .await
        .unwrap();
    let fresh = started.elapsed();
    let (mut page, html) = body_text(page).await;
    println!(
        "run 1 (fresh context) in {fresh:?}: status={} url={} html={}",
        page.status,
        page.final_url,
        html.len()
    );
    assert_eq!(page.status, 200);
    assert!(html.contains("from network script new"), "{html}");
    assert!(html.contains("webdriver=false"), "{html}");
    let shot = &page
        .files
        .iter()
        .find(|n| n.format == SCREENSHOT.format)
        .expect("screenshot")
        .data;
    assert!(shot.starts_with(b"\x89PNG"));
    let SessionCapture {
        identity,
        asked_hints,
        state,
    } = page
        .session
        .take()
        .expect("a capture was asked")
        .expect("captured");
    println!(
        "captured cookies {:?}, local storage {:?}",
        state.cookies.iter().map(|c| &c.name).collect::<Vec<_>>(),
        state.local_storage,
    );
    assert!(state.cookies.iter().any(|c| c.name == "seen"));
    assert!(
        state
            .local_storage
            .values()
            .any(|m| m.get("visits").is_some())
    );
    println!("identity: {identity:#?}");
    let built_in = IDENTITY.clone();
    assert_eq!(identity.transport, built_in.transport);
    let names = |h: &[(String, String)]| h.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(names(&identity.headers), names(&built_in.headers));
    let cookie = identity.headers.iter().find(|(n, _)| n == "cookie");
    assert_eq!(cookie.map(|(_, v)| v.as_str()), Some(""));
    assert_eq!(
        (identity.product.as_str(), identity.platform.as_str()),
        ("Chrome", "Linux")
    );
    assert_eq!(identity.client_hints, built_in.client_hints);
    assert_eq!(identity.navigator_platform, built_in.navigator_platform);
    succeed(&engine, &mut page).await;

    // 1b.
    let mut bad = Endpoint::start(|_| Reply {
        headers: vec![("content-type".into(), "text/html".into())],
        body: b"<p>accepted</p>".to_vec(),
    })
    .await
    .unwrap();
    let refused = engine
        .fetch(&context(
            &format!("https://localhost:{}/", bad.port),
            None,
            false,
            Vec::new(),
        ))
        .await;
    let err = refused.expect_err("a bad certificate is refused");
    println!("self-signed certificate: {err}");
    assert!(err.to_string().contains("ERR_CERT"), "{err}");
    let asked = tokio::time::timeout(Duration::from_millis(500), bad.next()).await;
    assert!(asked.is_err(), "no request got through: {asked:?}");
    assert_eq!(
        engine.warm(),
        vec![WarmKey {
            origin: url.clone(),
            exit: None,
        }]
    );

    // 2. Same origin and exit, on the warm route (only a warm route takes a
    // parked page): the parked page is reused (it still has the cookie run 1
    // set), then parked again.
    let mut warm = context(&url, None, false, Vec::new());
    warm.job.route = Route::Warm {
        instance: "chrome-smoke".into(),
    };
    let started = Instant::now();
    let page = engine.fetch(&warm).await.unwrap();
    let reused = started.elapsed();
    assert!(engine.warm().is_empty(), "parked page was not taken");
    let (mut page, html) = body_text(page).await;
    println!("run 2 (parked page) in {reused:?} vs fresh {fresh:?}");
    assert!(html.contains("from network script returning"), "{html}");
    succeed(&engine, &mut page).await;

    // 3. The bundle in a fresh context: its cookies and localStorage come
    // back (the scripts come from the network).
    let bundle = Arc::new(SessionBundle::new(
        &base,
        0,
        SessionCapture {
            identity,
            asked_hints,
            state,
        },
    ));
    let page = engine
        .fetch(&context(&url, Some(bundle), false, Vec::new()))
        .await
        .unwrap();
    let (_, html) = body_text(page).await;
    println!("run 3: {}", &html[..html.len().min(600)]);
    assert!(html.contains("from network script returning"), "{html}");
    assert!(html.contains("visits=1"), "{html}");
    engine.shutdown().await;
}

/// The page sees nothing of the engine.
#[tokio::test]
#[ignore = "needs a browser executable"]
async fn chrome_smoke_unobserved() {
    let exe = std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE");
    let (base, _) = fixture().await;
    let engine = engine(exe);
    // The frame reports as its script runs and every 100 ms after.
    let actions = vec![
        Action::Click {
            selector: "#btn".into(),
            optional: false,
        },
        Action::Type {
            selector: "#box".into(),
            text: "Hi 1".into(),
            optional: false,
        },
        Action::Scroll { screens: None },
        // `#det` is redrawn every 50 ms.
        Action::Wait { ms: 200 },
    ];
    let url = format!("{base}/detect.html");
    let page = engine
        .fetch(&acting(&url, None, false, Vec::new(), actions))
        .await
        .unwrap();
    let (_, html) = body_text(page).await;
    let det = detected(&html);
    println!("the page saw: {det:#}");
    assert_eq!(
        det["mainWorldCalls"],
        serde_json::json!([]),
        "main-world calls"
    );
    assert_eq!(
        (det["stackHits"].as_u64(), det["proxyHits"].as_u64()),
        (Some(0), Some(0))
    );
    assert_eq!(det["tz"], ZONE);
    assert_eq!(det["frame"]["tz"], ZONE, "the cross-site iframe's zone");
    assert_eq!(det["frame"]["stackHits"], 0);
    assert_eq!(det["click"], true, "a trusted click");
    assert!(det["moves"].as_u64() >= Some(1));
    assert_eq!(
        (det["keys"].as_u64(), det["typed"].as_str()),
        (Some(4), Some("Hi 1"))
    );
    assert!(det["wheel"].as_u64() >= Some(1), "trusted wheel events");
    engine.shutdown().await;
}

/// A consent notice over nothing.
#[tokio::test]
#[ignore = "needs a browser executable"]
async fn chrome_smoke_consent() {
    let exe = std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE");
    let (base, _) = fixture().await;
    let judge = nr_scraper::judge::Judge::new(
        nr_shared::seed::Held::new(nr_testing::judge::compiled(
            &[nr_testing::judge::base_dir()],
        )),
        nr_scraper::judge::Limits::default(),
        Arc::new(nr_testing::site::base_rules()),
        nr_shared::time::Clock::Wall,
    );
    let seed = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../seed/scraper/actions");
    let programs = nr_testing::actions::read_dirs(&[&seed]).unwrap();
    let engine = engine_with(
        Source::executable(exe),
        judge,
        nr_scraper::actions::Programs::new(programs),
    );
    let ctx = context(&format!("{base}/consent.html"), None, false, Vec::new());
    let page = engine.fetch(&ctx).await.unwrap();
    let (_, html) = body_text(page).await;
    println!("verdict {:?}", ctx.notes.noted().verdict());
    assert!(html.contains("The article behind the notice"), "{html}");
    assert!(!html.contains("didomi-popup"), "{html}");
    assert_eq!(
        ctx.notes.noted().verdict().and_then(|v| v.rule),
        None,
        "whole"
    );
    engine.shutdown().await;
}

/// A step dropped while its page is still loading (a cancelled step) leaves the browser serving the
/// next step.
#[tokio::test]
#[ignore = "needs a browser executable"]
async fn chrome_smoke_navigation_dropped() {
    let exe = std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE");
    let (base, never) = fixture().await;
    let engine = engine(exe);
    let hanging = context(&format!("{base}/hang.html"), None, false, Vec::new());
    tokio::select! {
        done = engine.fetch(&hanging) => panic!("a page that never loads finished: {:?}", done.is_ok()),
        () = never.notified() => {}
    }
    let page = engine
        .fetch(&context(
            &format!("{base}/index.html"),
            None,
            false,
            Vec::new(),
        ))
        .await
        .unwrap();
    let (page, html) = body_text(page).await;
    assert_eq!(page.status, 200);
    assert!(html.contains("from network script new"), "{html}");
    engine.shutdown().await;
}

/// The resource store: a content-hashed script two fresh contexts brought (each its own) is given
/// to a third from the store, fulfilled in the browser's place, and runs as if the site had
/// answered.
#[tokio::test]
#[ignore = "needs a browser executable"]
async fn chrome_smoke_stored() {
    let exe = std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE");
    let (base, _) = fixture().await;
    let heads = Arc::new(MemoryResourceHeadStore::default());
    let mut engine = engine(exe);
    engine.equipment.store = Arc::new(ResourceStore::new(
        heads.clone(),
        Arc::new(MemoryBodies::default()),
        64 << 20,
        Clock::Wall,
    ));
    let url = format!("{base}/stored.html");
    let entry = entry_key(None, &format!("{base}/static/app.3f2a9c1b.js"));
    for run in 1..=3 {
        // A page dropped is not parked: each run is a fresh context.
        let ctx = context(&url, None, false, Vec::new());
        let page = engine.fetch(&ctx).await.unwrap();
        let (_, html) = body_text(page).await;
        let requests = ctx.notes.noted().requests.expect("counted");
        println!("run {run}: {requests:?}");
        assert!(html.contains("from the stored script"), "{html}");
        if run == 3 {
            assert!(requests.from_store >= 1, "{requests:?}");
            break;
        }
        assert_eq!(requests.from_store, 0, "{requests:?}");
        // What the run brought is kept by a task of its own: a live browser's test looks again
        // until it is.
        let until = Instant::now() + Duration::from_secs(5);
        let brought = loop {
            let head = heads.head(&entry).await.unwrap();
            let brought = head.map_or(0, |h| h.brought_by.len());
            if brought >= run || Instant::now() >= until {
                break brought;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        };
        assert_eq!(brought, run, "the contexts that brought it");
    }
    engine.shutdown().await;
}

/// A session's cookies as the browser sends them, given to its context as the heavy engine gives
/// them.
#[tokio::test]
#[ignore = "needs a browser executable"]
async fn chrome_smoke_cookies() {
    use axum::Router;
    use axum::http::header::{CONTENT_TYPE, COOKIE, HOST, SET_COOKIE};
    use axum::http::{HeaderMap, Uri};
    use axum::response::IntoResponse;
    use nr_scraper::interfaces::bundle::{Cookie, SameSite, SessionState};

    const PAGE: &str = "<!DOCTYPE html><html><head><script src=\"/s.js\"></script>\
        <script src=\"http://sub.nr.localhost:PORT/s.js\"></script></head>\
        <body>cookies</body></html>";
    let exe = std::env::var("NR_CHROME_SMOKE_EXECUTABLE").expect("NR_CHROME_SMOKE_EXECUTABLE");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    // Each address asked for (its host and path), with its `Cookie` header.
    let asked: Arc<std::sync::Mutex<Vec<(String, String)>>> = Arc::default();
    let seen = asked.clone();
    let page = PAGE.replace("PORT", &port.to_string());
    let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap| {
        let (seen, page) = (seen.clone(), page.clone());
        async move {
            let text = |name| {
                headers
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_string()
            };
            let at = format!("{}{}", text(HOST), uri.path());
            seen.lock().unwrap().push((at, text(COOKIE)));
            match uri.path() {
                "/s.js" => ([(CONTENT_TYPE, "text/javascript")], String::new()).into_response(),
                // A cookie its scripts' requests do not carry.
                _ => (
                    [
                        (CONTENT_TYPE, "text/html"),
                        (SET_COOKIE, "reply=1; Path=/elsewhere"),
                    ],
                    page,
                )
                    .into_response(),
            }
        }
    });
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let base = format!("http://nr.localhost:{port}");
    let cookie = |name: &str, host_only: bool| Cookie {
        name: name.into(),
        value: "1".into(),
        domain: "nr.localhost".into(),
        host_only,
        path: "/".into(),
        expires: None,
        secure: false,
        http_only: false,
        same_site: Some(SameSite::Lax),
    };
    let bundle = Arc::new(SessionBundle::new(
        &base,
        0,
        SessionCapture {
            identity: (**IDENTITY).clone(),
            asked_hints: BTreeMap::default(),
            state: SessionState {
                cookies: vec![cookie("domain", false), cookie("host", true)],
                ..SessionState::default()
            },
        },
    ));
    let engine = engine(exe);
    let url = format!("{base}/cookies.html");
    let page = engine
        .fetch(&context(&url, Some(bundle), false, Vec::new()))
        .await
        .unwrap();
    // The document's reply is read with the headers it came with over the wire, its `Set-Cookie`
    // among them.
    let set: Vec<_> = page.headers.get_all(SET_COOKIE).iter().collect();
    assert_eq!(set, ["reply=1; Path=/elsewhere"]);
    drop(page);
    let sent = |at: &str| {
        let asked = asked.lock().unwrap();
        let (_, cookie) = asked
            .iter()
            .find(|(asked, _)| asked == at)
            .unwrap_or_else(|| panic!("{at} was not asked for: {asked:?}"));
        let mut names: Vec<String> = cookie
            .split("; ")
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .collect();
        names.sort();
        names
    };
    println!("cookies sent: {:?}", asked.lock().unwrap());
    let host = format!("nr.localhost:{port}");
    assert_eq!(
        sent(&format!("{host}/cookies.html")),
        ["domain=1", "host=1"]
    );
    assert_eq!(sent(&format!("{host}/s.js")), ["domain=1", "host=1"]);
    assert_eq!(sent(&format!("sub.{host}/s.js")), ["domain=1"]);
    engine.shutdown().await;
}
