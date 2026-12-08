//! The light engine's renderer under a live test, whichever tool renders: a renderer and what its
//! pages are opened with, a page loaded, a connection the test cuts, the checks every renderer
//! passes (what wakes readiness, a step's cookies), and the readiness check on the bench origin
//! over a table of pages. Each light scraper's live tests keep their own pages and their tool's own
//! expectations.

#![expect(
    clippy::print_stdout,
    reason = "a live check prints what it saw, for the one who runs it"
)]

use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use futures::StreamExt;
use nr_scraper::engine::light::{LightRenderer, RenderPage, RenderRequest, Renderer};
use nr_scraper::engine::live::PageEvent;
use nr_scraper::interfaces::bundle::{BrowserIdentity, Cookie, SameSite};
use nr_scraper::interfaces::tool::{HttpClient, RenderTool};
use nr_scraper::interfaces::{EngineNotes, FetchContext, Traffic};
use nr_scraper::{FetchedPage, LightConfig, LightEngine, ScrapeEngine};
use nr_shared::config::ConfigFile;
use nr_shared::model::ScrapeJob;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use crate::engine::Equipped;

/// A renderer on `tool` of `tabs` tabs: its sampler on a given machine of as many cores.
pub fn renderer(tool: impl RenderTool, tabs: usize) -> LightRenderer {
    LightRenderer::new(
        tool,
        &nr_shared::machine::Machine::of(1 << 30, tabs)
            .sampler()
            .unwrap(),
    )
}

/// Who the pages are told they are shown by: the light engine's built-in identity, as nr-scraper's
/// test fixtures keep a copy of it (its tests check the copy is the identity).
pub static IDENTITY: LazyLock<Arc<BrowserIdentity>> = LazyLock::new(|| {
    Arc::new(
        serde_json::from_str(include_str!(
            "../../nr-scraper/tests/fixtures/interfaces/identity/chrome-158-linux.json"
        ))
        .expect("chrome-158-linux.json"),
    )
});

/// A page of `origin` opened through the relay at `proxy`, with `cookies`.
pub fn request<'a>(proxy: &'a str, cookies: &'a [Cookie], origin: &'a str) -> RenderRequest<'a> {
    RenderRequest {
        proxy,
        cookies,
        origin,
        identity: &IDENTITY,
        clock: nr_shared::time::Clock::Wall,
        notes: EngineNotes::default(),
    }
}

/// A page that makes no request.
pub fn nowhere() -> RenderRequest<'static> {
    request("http://127.0.0.1:9", &[], "http://127.0.0.1:9")
}

/// Navigate to `url` and follow the page's events until its document's load: true when it came.
pub async fn loaded(page: &mut Box<dyn RenderPage>, url: &str) -> bool {
    let mut events = page.events().await.unwrap();
    page.goto(url, Instant::now() + Duration::from_secs(30))
        .await
        .unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while let Ok(Some(event)) = tokio::time::timeout_at(until, events.next()).await {
        if matches!(event, PageEvent::Loaded) {
            return true;
        }
    }
    false
}

/// A request's head, read whole from `conn`; `None` when the connection ended first.
async fn head(conn: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match conn.read(&mut buf).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    Some(String::from_utf8_lossy(&head).into_owned())
}

/// A stand-in for the light engine's relay at `host`, each connection answered by `answer`: its
/// proxy address.
async fn stand_in<F, Fut>(host: &str, answer: F) -> String
where
    F: Fn(TcpStream) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let listener = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            tokio::spawn(answer(conn));
        }
    });
    format!("http://{host}:{port}")
}

/// A TCP relay to a renderer whose connections the test cuts.
#[derive(Debug)]
pub struct Cuttable {
    /// Where it listens, `host:port`.
    pub address: String,
    pipes: Arc<Mutex<Vec<JoinHandle<()>>>>,
}

impl Cuttable {
    /// A relay to `upstream` (`host:port`).
    pub async fn to(upstream: String) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let pipes: Arc<Mutex<Vec<JoinHandle<()>>>> = Arc::default();
        let held = pipes.clone();
        tokio::spawn(async move {
            loop {
                let (mut down, _) = listener.accept().await.unwrap();
                let upstream = upstream.clone();
                held.lock().unwrap().push(tokio::spawn(async move {
                    let mut up = TcpStream::connect(upstream).await.unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut down, &mut up).await;
                }));
            }
        });
        Self { address, pipes }
    }

    /// Every connection through it, cut.
    pub fn cut(&self) {
        for pipe in self.pipes.lock().unwrap().drain(..) {
            pipe.abort();
        }
    }
}

/// The events check's site, which only the stand-in relay answers.
const EVENTS_ORIGIN: &str = "http://nr-events.test";

/// The page: a script by markup, one its inline script adds, one the site refuses.
const EVENTS_PAGE: &str = "<!DOCTYPE html><html><head><script src=\"/markup.js\"></script></head>\
    <body><div id=out>sent</div><div id=data></div>\
    <script>var s = document.createElement('script'); s.src = '/inserted.js'; \
    document.head.appendChild(s);</script>\
    <script src=\"/missing.js\"></script></body></html>";

const MARKUP: &str = "document.documentElement.setAttribute('data-markup', 'ran');";

/// Draws, asks for data, draws it, and draws once more a timer later.
const INSERTED: &str = "document.getElementById('out').textContent = 'drawn by inserted';\
    fetch('/data').then(function (r) { return r.text(); }).then(function (t) {\
      document.getElementById('data').textContent = t;\
      setTimeout(function () { var p = document.createElement('p'); p.id = 'late';\
        p.textContent = 'late'; document.body.appendChild(p); }, 300);\
    });";

/// Each address of the site: its path, how late it is answered (ms), its status, its type and its
/// body.
const REPLIES: &[(&str, u64, u16, &str, &str)] = &[
    ("/page", 0, 200, "text/html", EVENTS_PAGE),
    ("/markup.js", 300, 200, "text/javascript", MARKUP),
    ("/inserted.js", 600, 200, "text/javascript", INSERTED),
    ("/data", 400, 200, "text/plain", "data drawn"),
    ("/missing.js", 0, 404, "text/plain", "not found"),
];

/// Run in the isolated world of each document.
const MEASURE: &str = r"(() => {
  if (window !== window.top || globalThis.__nrEvents) return;
  const seen = [];
  let waiters = [];
  const name = (n) =>
    n.nodeType === 1 ? n.localName + (n.id ? '#' + n.id : '') : n.nodeType === 3 ? '#text ' + n.data : n.nodeName;
  const note = (what) => {
    seen.push(what);
    const due = waiters;
    waiters = [];
    for (const w of due) w();
  };
  const fired = (e) => {
    const out = document.getElementById('out');
    note(e.type + ' ' + e.target.src + ' out=' + (out ? out.textContent : '-'));
  };
  new MutationObserver((records) => {
    for (const r of records) {
      if (r.type === 'childList') {
        for (const n of r.addedNodes) {
          note('added ' + name(n) + ' to ' + name(r.target));
          if (n.nodeType === 1 && n.localName === 'script') {
            n.addEventListener('load', fired);
            n.addEventListener('error', fired);
          }
        }
      } else if (r.type === 'attributes') {
        note('attribute ' + r.attributeName + ' of ' + name(r.target));
      } else {
        note('text of ' + name(r.target.parentNode));
      }
    }
  }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
  Object.defineProperty(globalThis, '__nrEvents', {
    value: (v) => new Promise((resolve) => {
      const answer = () => resolve(seen.slice(v));
      if (seen.length > v) answer(); else waiters.push(answer);
    }),
  });
})();";

/// What each reply of the events site was, and when.
type Replied = Arc<Mutex<Vec<(Instant, String)>>>;

/// One request to the events site: [`REPLIES`] answered, each its delay late; anything else
/// refused.
async fn events_answer(mut conn: TcpStream, replied: Replied) {
    let Some(text) = head(&mut conn).await else {
        return;
    };
    let target = text.split(' ').nth(1).unwrap_or_default().to_string();
    let path = target.strip_prefix(EVENTS_ORIGIN).unwrap_or(&target);
    let Some((_, late, status, kind, body)) = REPLIES.iter().find(|r| r.0 == path) else {
        let _ = conn
            .write_all(
                b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            )
            .await;
        return;
    };
    // The site's own slowness.
    tokio::time::sleep(Duration::from_millis(*late)).await;
    let reply = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = conn.write_all(reply.as_bytes()).await;
    replied
        .lock()
        .unwrap()
        .push((Instant::now(), format!("replied {path} {status}")));
}

/// What wakes the light engine's readiness in `renderer`'s pages: what the isolated world sees of
/// a page whose scripts come late, through a stand-in relay the renderer reaches at `relay_host`.
pub async fn events(renderer: &LightRenderer, relay_host: &str) {
    let replied = Replied::default();
    let log = replied.clone();
    let proxy = stand_in(relay_host, move |conn| events_answer(conn, log.clone())).await;
    let mut page = renderer
        .open(request(&proxy, &[], EVENTS_ORIGIN))
        .await
        .unwrap();
    page.add_world_script(MEASURE).await.unwrap();
    let started = Instant::now();
    page.goto(
        &format!("{EVENTS_ORIGIN}/page"),
        Instant::now() + Duration::from_secs(30),
    )
    .await
    .unwrap();
    let until = started + Duration::from_secs(10);
    // Each item the isolated world saw, with when its answer came.
    let mut seen: Vec<(Instant, String)> = Vec::new();
    while !seen.iter().any(|(_, s)| s.starts_with("added p#late")) {
        let asked = format!("globalThis.__nrEvents ? __nrEvents({}) : null", seen.len());
        let answer = tokio::time::timeout_at(until, page.evaluate(&asked))
            .await
            .unwrap_or_else(|_| panic!("no more came; seen {seen:?}"))
            .unwrap();
        let items = answer
            .as_array()
            .unwrap_or_else(|| panic!("the world script is not there: {answer}"));
        let at = Instant::now();
        seen.extend(items.iter().map(|i| (at, i.as_str().unwrap().to_string())));
    }
    let mut timeline = replied.lock().unwrap().clone();
    timeline.extend(seen.iter().cloned());
    timeline.sort_by_key(|(at, _)| *at);
    for (at, what) in &timeline {
        println!(
            "EVENTS {:>5} ms {what}",
            at.duration_since(started).as_millis()
        );
    }
    let has = |what: &str| seen.iter().any(|(_, s)| s.starts_with(what));
    assert!(has("added #text drawn by inserted to div#out"), "{seen:?}");
    assert!(has("added #text data drawn to div#data"), "{seen:?}");
    assert!(has(&format!("load {EVENTS_ORIGIN}/markup.js")), "{seen:?}");
    assert!(
        has(&format!(
            "load {EVENTS_ORIGIN}/inserted.js out=drawn by inserted"
        )),
        "{seen:?}"
    );
    assert!(
        has(&format!("error {EVENTS_ORIGIN}/missing.js")),
        "{seen:?}"
    );
    page.close().await;
}

/// The cookies check's page, on the cookies' host: it loads a script from a subdomain.
const COOKIES_URL: &str = "http://nr-cookies.test/";

/// The script, on a subdomain of the cookies' host.
const SCRIPT_URL: &str = "http://sub.nr-cookies.test/s.js";

const COOKIES_PAGE: &str = "<!DOCTYPE html><html><head>\
    <script src=\"http://sub.nr-cookies.test/s.js\"></script></head><body>cookies</body></html>";

/// Each address asked for, with the `Cookie` header it came with.
type Asked = Arc<Mutex<Vec<(String, String)>>>;

/// One request to the cookies' site: [`COOKIES_URL`] and [`SCRIPT_URL`] answered, what it carried
/// recorded.
async fn cookies_answer(mut conn: TcpStream, asked: Asked) {
    let Some(text) = head(&mut conn).await else {
        return;
    };
    let target = text.split(' ').nth(1).unwrap_or_default().to_string();
    let cookie = text
        .lines()
        .find_map(|l| {
            let (name, value) = l.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("cookie")
                .then(|| value.trim().to_string())
        })
        .unwrap_or_default();
    asked.lock().unwrap().push((target.clone(), cookie));
    let (kind, body) = match target.as_str() {
        COOKIES_URL => ("text/html", COOKIES_PAGE),
        _ => ("text/javascript", ""),
    };
    let reply = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = conn.write_all(reply.as_bytes()).await;
}

/// A step's cookies as a page in `renderer` sends them, given to its page as the light engine
/// gives them, through a stand-in relay the renderer reaches at `relay_host`: a domain cookie goes
/// to a subdomain, a host-only one does not.
pub async fn cookies(renderer: &LightRenderer, relay_host: &str) {
    let asked = Asked::default();
    let seen = asked.clone();
    let proxy = stand_in(relay_host, move |conn| cookies_answer(conn, seen.clone())).await;
    let cookie = |name: &str, host_only: bool| Cookie {
        name: name.into(),
        value: "1".into(),
        domain: "nr-cookies.test".into(),
        host_only,
        path: "/".into(),
        expires: None,
        secure: false,
        http_only: false,
        same_site: Some(SameSite::Lax),
    };
    let cookies = [cookie("domain", false), cookie("host", true)];
    let mut page = renderer
        .open(request(&proxy, &cookies, "http://nr-cookies.test"))
        .await
        .unwrap();
    assert!(loaded(&mut page, COOKIES_URL).await, "the page loaded");
    let sent = |url: &str| {
        let asked = asked.lock().unwrap();
        let (_, cookie) = asked
            .iter()
            .find(|(target, _)| target == url)
            .unwrap_or_else(|| panic!("{url} was not asked for: {asked:?}"));
        let mut names: Vec<String> = cookie
            .split("; ")
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .collect();
        names.sort();
        names
    };
    println!("cookies sent: {:?}", asked.lock().unwrap());
    assert_eq!(sent(COOKIES_URL), ["domain=1", "host=1"]);
    assert_eq!(sent(SCRIPT_URL), ["domain=1"]);
    page.close().await;
}

/// The bench origin, as the readiness check reaches it.
pub const BENCH_ORIGIN: &str = "http://nr-bench-origin";

/// A page of the readiness check: its path on the bench origin, how long after its commit it is
/// whole (none: it is never delivered), how long after it is ready at the latest, and what it holds
/// then.
pub type Fixture = (&'static str, Option<u64>, Option<u64>, Option<&'static str>);

/// The light engine on `http` and `tool`, configured by the file at `config`, equipped as the
/// runtime equips it, with the base judge and no programs.
pub fn engine(config: &str, http: impl HttpClient, tool: impl RenderTool) -> Equipped<LightEngine> {
    let file = ConfigFile::read(config).unwrap();
    let renderer = Box::new(renderer(tool, 4)) as Box<dyn Renderer>;
    let sizes = nr_scraper::LightSizes {
        steps: crate::machine::places(8),
        connections: 1 << 20,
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
        crate::judge::base(),
        nr_scraper::actions::Programs::default(),
    )
}

/// A step that renders the whole page at `url` of the bench origin.
pub fn context(url: &str) -> FetchContext {
    let job: ScrapeJob = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole", "url": url,
        "site": {"origin": BENCH_ORIGIN, "template": null}, "proxy": null, "route": {"state": "new"},
        "capture_session": false, "actions": [], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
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

/// The HTML a delivered page held.
pub fn held_html(page: &FetchedPage) -> String {
    page.judged
        .iter()
        .flat_map(|judged| &judged.held.chunks)
        .map(|chunk| String::from_utf8_lossy(chunk))
        .collect()
}

/// Each of `fixtures` fetched by `engine` from the bench origin: delivered no sooner than it is
/// whole, no later than its latest, holding what it holds then. The engine is shut down after.
pub async fn ready(engine: &Equipped<LightEngine>, fixtures: &[Fixture]) {
    for (path, whole, latest, holds) in fixtures {
        let url = format!("{BENCH_ORIGIN}{path}");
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
            assert!(
                held_html(&page).contains(holds),
                "{path} delivered without `{holds}`"
            );
        }
    }
    engine.shutdown().await;
}
