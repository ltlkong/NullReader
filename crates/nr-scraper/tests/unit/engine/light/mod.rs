//! The light engine's decisions, with scripted tools.

use crate::interfaces::EngineNotes;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use crate::actions::PageError;
use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use http::header::{CONTENT_ENCODING, CONTENT_TYPE, SET_COOKIE, USER_AGENT};
use http::{HeaderMap, HeaderValue, Method};
use nr_shared::model::{FailureReason, Means, Verb, WarmKey};

use super::*;
use crate::engine::equipped::Equipped;
use crate::engine::live::{LivePage, PageEvent, PageEvents};
use crate::engine::ready;
use crate::interfaces::bundle::{BrowserIdentity, Cookie};
use crate::interfaces::bundle::{SessionCapture, SessionState};
use crate::interfaces::tool::{HttpSession, Requester};
use crate::interfaces::{NetError, Traffic};
use crate::judge::Judge;

/// What a scripted response is: a body in chunks, or a send error.
#[derive(Clone)]
enum Reply {
    Ok {
        status: u16,
        headers: HeaderMap,
        /// URL after redirects, when not the asked one.
        final_url: Option<String>,
        chunks: Vec<String>,
    },
    Err,
}

fn html(chunks: &[String]) -> Reply {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
    Reply::Ok {
        status: 200,
        headers,
        final_url: None,
        chunks: chunks.to_vec(),
    }
}

#[derive(Default)]
struct Site {
    replies: HashMap<String, Reply>,
    /// Every request the HTTP client was asked to send, in order.
    sent: Vec<HttpRequest>,
    /// Whether each visitor's connections are open, a visitor each time the client made new ones.
    visitors: Vec<Arc<tokio::sync::watch::Sender<bool>>>,
}

/// An HTTP client serving scripted replies by URL, from one shared log.
#[derive(Clone, Default)]
struct Http(Arc<Mutex<Site>>);

impl Http {
    fn reply(self, url: &str, reply: Reply) -> Self {
        self.0
            .lock()
            .unwrap()
            .replies
            .insert(url.to_string(), reply);
        self
    }

    fn sent(&self) -> Vec<HttpRequest> {
        self.0.lock().unwrap().sent.clone()
    }

    /// How many visitors' connections the client made.
    fn visitors(&self) -> usize {
        self.0.lock().unwrap().visitors.len()
    }

    /// The proxy or the site closes every connection open.
    fn close(&self) {
        for open in &self.0.lock().unwrap().visitors {
            open.send_replace(false);
        }
    }
}

/// One visitor's connections to the scripted site: open once a request went out on them, until
/// [`Http::close`].
#[derive(Clone)]
struct Connected {
    http: Http,
    open: Arc<tokio::sync::watch::Sender<bool>>,
}

impl Connections for Connected {
    fn session(
        &self,
        _ctx: &FetchContext,
        _: &BrowserIdentity,
    ) -> Result<Arc<dyn HttpSession>, ScrapeError> {
        Ok(Arc::new(self.clone()))
    }

    fn bytes(&self) -> u64 {
        1 << 10
    }

    fn closed(&self) -> futures::future::BoxFuture<'static, ()> {
        let mut open = self.open.subscribe();
        Box::pin(async move {
            let _ = open.wait_for(|open| !open).await;
        })
    }
}

#[async_trait]
impl HttpSession for Connected {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        if req.kept_only && !*self.open.borrow() {
            return Err(ScrapeError::network(
                NetError::NotKept,
                "no connection is kept to send it on",
            ));
        }
        let resp = self.http.send(req).await?;
        self.open.send_replace(true);
        Ok(resp)
    }

    fn state(&self) -> Result<SessionState, ScrapeError> {
        self.http.state()
    }

    fn cookies_for(&self, url: &str) -> Result<Vec<(String, String)>, ScrapeError> {
        self.http.cookies_for(url)
    }
}

fn session_cookie() -> Cookie {
    Cookie {
        name: "sid".into(),
        value: "from-session".into(),
        domain: "a.com".into(),
        host_only: true,
        path: "/".into(),
        expires: None,
        secure: true,
        http_only: true,
        same_site: None,
    }
}

#[async_trait]
impl HttpSession for Http {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        let mut site = self.0.lock().unwrap();
        site.sent.push(req.clone());
        let reply = site.replies.get(&req.url).cloned().unwrap_or(Reply::Err);
        match reply {
            Reply::Err => Err(ScrapeError::network(
                NetError::ProxyConnect,
                "proxy http://user:secret@p.example:8080 refused",
            )),
            Reply::Ok {
                status,
                headers,
                final_url,
                chunks,
            } => Ok(HttpResponse {
                status,
                headers,
                final_url: final_url.unwrap_or(req.url),
                headers_at: Instant::now(),
                body: futures::stream::iter(chunks.into_iter().map(|c| Ok(Bytes::from(c)))).boxed(),
            }),
        }
    }

    fn state(&self) -> Result<SessionState, ScrapeError> {
        Ok(SessionState {
            cookies: vec![session_cookie()],
            ..SessionState::default()
        })
    }

    fn cookies_for(&self, _: &str) -> Result<Vec<(String, String)>, ScrapeError> {
        Ok(Vec::new())
    }
}

impl HttpClient for Http {
    fn presents(&self, _: &BrowserIdentity) -> bool {
        true
    }

    fn connections(&self) -> Result<Arc<dyn Connections>, ScrapeError> {
        let open = Arc::new(tokio::sync::watch::Sender::new(false));
        self.0.lock().unwrap().visitors.push(open.clone());
        Ok(Arc::new(Connected {
            http: self.clone(),
            open,
        }))
    }
}

/// One CA for the test process (generating one is not free).
static CA: LazyLock<(String, String)> = LazyLock::new(crate::net::relay::made_ca::test_ca);

/// Where the scripted renderer's client does its I/O through the relay: a runtime of its own, kept
/// for the test binary's life. Awaited from a blocking task, which keeps a paused clock from
/// advancing while the I/O (the relay's answer included) is in flight.
fn real_io() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap()
    })
}

/// What the scripted renderer was given and loaded.
#[derive(Default)]
struct Run {
    url: Option<String>,
    proxy: Option<String>,
    cookies: Vec<Cookie>,
    /// The scripts its pages were given in their main world.
    page_scripts: Vec<String>,
    /// Status, headers and body of every load, the document first.
    loads: Vec<(u16, HeaderMap, Bytes)>,
    /// The size each read of its document with its frames was to stay within.
    framed_within: Vec<usize>,
}

/// Renders a page: loads `url`, then each of `requests`, through the proxy it is given, then goes
/// to the document `goes_to` names when it names one, then returns `html`.
#[derive(Clone)]
struct Page {
    html: String,
    requests: Vec<&'static str>,
    /// The document its script goes to once its requests came.
    goes_to: Option<&'static str>,
    run: Arc<Mutex<Run>>,
    /// Its document never finishes parsing, a loader stays in its view, and it loads nothing.
    loading: bool,
    /// What the session's localStorage script records in its pages.
    storage_report: Option<serde_json::Value>,
    /// What the actions module did on its pages, in turn.
    acted: Arc<Mutex<Vec<String>>>,
    /// Its document goes away under the read of it.
    moves: bool,
    /// Its document with the frames it shows read into it; none: it holds no frame.
    framed: Option<String>,
    /// Its main thread answers no read of its document.
    busy: bool,
}

impl Page {
    fn new(html: impl Into<String>, requests: Vec<&'static str>) -> Self {
        Self {
            html: html.into(),
            requests,
            goes_to: None,
            run: Arc::default(),
            loading: false,
            storage_report: None,
            acted: Arc::default(),
            moves: false,
            framed: None,
            busy: false,
        }
    }

    fn acted(&self) -> Vec<String> {
        self.acted.lock().unwrap().clone()
    }

    fn rendered(&self) -> bool {
        self.run.lock().unwrap().url.is_some()
    }
}

/// A page of the scripted renderer.
struct Opened {
    page: Page,
    client: reqwest::Client,
    events: Mutex<Option<tokio::sync::mpsc::UnboundedReceiver<PageEvent>>>,
    tell: tokio::sync::mpsc::UnboundedSender<PageEvent>,
    url: Mutex<Option<String>>,
    /// The documents its main frame committed.
    documents: AtomicU64,
    /// The session's localStorage script was planted.
    planted: bool,
    /// How many things were done on it.
    done: tokio::sync::watch::Sender<i64>,
}

#[async_trait]
impl Renderer for Page {
    fn acts(&self) -> &'static [Verb] {
        &[Verb::Click]
    }
    fn lays_out(&self) -> bool {
        false
    }
    fn scopes_styles(&self) -> bool {
        true
    }
    /// It connects to the relay from loopback.
    fn address(&self) -> crate::net::accept::BrowserAddress {
        crate::net::accept::BrowserAddress::default()
    }
    /// It is always there.
    async fn reach(&self) -> Result<(), ScrapeError> {
        Ok(())
    }

    async fn open(&self, req: RenderRequest<'_>) -> Result<Box<dyn RenderPage>, ScrapeError> {
        {
            let mut run = self.run.lock().unwrap();
            run.proxy = Some(req.proxy.to_string());
            run.cookies = req.cookies.to_vec();
        }
        let client = reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(req.proxy).unwrap())
            .tls_certs_only([reqwest::Certificate::from_pem(CA.0.as_bytes()).unwrap()])
            .build()
            .unwrap();
        let (tell, events) = tokio::sync::mpsc::unbounded_channel();
        Ok(Box::new(Opened {
            page: self.clone(),
            client,
            events: Mutex::new(Some(events)),
            tell,
            url: Mutex::new(None),
            documents: AtomicU64::new(0),
            planted: false,
            done: tokio::sync::watch::channel(0).0,
        }))
    }
}

#[async_trait]
impl LivePage for Opened {
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        let mut events = self.events.lock().unwrap().take().expect("asked once");
        Ok(Box::pin(futures::stream::poll_fn(move |cx| {
            events.poll_recv(cx)
        })))
    }
    async fn add_world_script(&mut self, source: &str) -> Result<(), ScrapeError> {
        self.planted |= source.contains("__nrLocalStorage");
        Ok(())
    }
    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError> {
        // Answered after a round trip, as a renderer answers: what the page told meanwhile is
        // heard first.
        tokio::task::yield_now().await;
        if expression.contains("__nrLocalStorage") {
            return Ok(match (&self.page.storage_report, self.planted) {
                (Some(report), true) => report.clone(),
                _ => serde_json::json!(["https://a.com", null]),
            });
        }
        let asked: Vec<&str> = expression
            .split("next(")
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .expect("the probe is asked for its next reading")
            .split(',')
            .map(str::trim)
            .collect();
        let after: i64 = asked[0].parse().unwrap();
        // Nothing moves on the page but what is done on it, and its main thread is idle at once.
        let mut done = self.done.subscribe();
        let version = if asked[1] == "true" {
            *done.borrow() + 1
        } else {
            *done.wait_for(|done| 1 + done > after).await.unwrap() + 1
        };
        let loaders = u64::from(self.page.loading);
        Ok(serde_json::json!({
            "version": version, "dom": version, "loaded": !self.page.loading, "unidled": false, "busy_ms": 0,
            "since_work_ms": 5000, "pieces": 0, "shown": 200, "content": 200,
            "brought_back": loaders, "loaders_shown": loaders
        }))
    }
    async fn html(&self, _: &str) -> Result<(Bytes, serde_json::Value), ScrapeError> {
        if self.page.moves {
            return Err(ScrapeError::Moved("read document: gone".into()));
        }
        if self.page.busy {
            return std::future::pending().await;
        }
        Ok((Bytes::from(self.page.html.clone()), serde_json::Value::Null))
    }
    async fn framed_html(&self, most: usize, _: Instant) -> Result<Option<Bytes>, ScrapeError> {
        if self.page.moves {
            return Err(ScrapeError::Moved("read document: gone".into()));
        }
        self.page.run.lock().unwrap().framed_within.push(most);
        Ok(self.page.framed.clone().map(Bytes::from))
    }
    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        Ok(self.url.lock().unwrap().clone())
    }
    async fn documents(&self) -> u64 {
        self.documents.load(Ordering::SeqCst)
    }
}

impl Opened {
    /// Its main frame commits the document at `url`.
    fn commit(&self, url: &str) {
        *self.url.lock().unwrap() = Some(url.to_string());
        self.documents.fetch_add(1, Ordering::SeqCst);
        let _ = self.tell.send(PageEvent::Committed {
            url: url.to_string(),
            error_page: false,
        });
    }

    /// Load `url` through the relay, as a document of its main frame when `document`.
    async fn load(&self, url: &str, document: bool) {
        let mut asked = self.client.get(url).header(USER_AGENT, "Renderer-a/1");
        if document {
            asked = asked.header("sec-fetch-dest", "document");
        }
        let loading = async move {
            let resp = asked.send().await.unwrap();
            let (status, headers) = (resp.status().as_u16(), resp.headers().clone());
            (status, headers, resp.bytes().await.unwrap())
        };
        let loaded = tokio::task::spawn_blocking(move || real_io().block_on(loading))
            .await
            .unwrap();
        self.page.run.lock().unwrap().loads.push(loaded);
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "what each of the fake page's actions gives"
    )]
    fn did(&self, what: String) -> Result<(), PageError> {
        self.page.acted.lock().unwrap().push(what);
        self.done.send_modify(|done| *done += 1);
        Ok(())
    }
}

/// A click is recorded as its target's box is read, its target found; the pointer goes where it
/// is sent; the rest is not for this renderer.
#[async_trait]
impl crate::actions::Page for Opened {
    fn pointer(&self) -> Option<(f64, f64)> {
        None
    }
    async fn type_text(&self, _: &str) -> Result<(), PageError> {
        unreachable!("type_text")
    }
    async fn press(&self, _: &str) -> Result<(), PageError> {
        unreachable!("press")
    }
    async fn wheel(&self, _: f64, _: f64, _: f64, _: f64) -> Result<(), PageError> {
        unreachable!("wheel")
    }
    async fn pointer_move(&self, _: f64, _: f64) -> Result<(), PageError> {
        Ok(())
    }
    async fn pointer_down(&self, _: f64, _: f64) -> Result<(), PageError> {
        Ok(())
    }
    async fn pointer_up(&self, _: f64, _: f64) -> Result<(), PageError> {
        Ok(())
    }
    async fn find(&self, _: &str, _: Instant) -> Result<crate::actions::Area, PageError> {
        unreachable!("find")
    }
    async fn screencast(
        &self,
    ) -> Result<tokio::sync::watch::Receiver<Option<crate::actions::ScreenFrame>>, PageError> {
        unreachable!("screencast")
    }
    /// A click's target is on the page.
    async fn wait_for(&self, _: &str, _: Instant) -> Result<(), PageError> {
        Ok(())
    }
    async fn select_option(&self, _: &str, _: &str) -> Result<(), PageError> {
        unreachable!("select_option")
    }
    async fn reload(&mut self) -> Result<(), PageError> {
        unreachable!("reload")
    }
    fn reloaded(&self) -> bool {
        unreachable!("reloaded")
    }
    async fn document_set_cookies(&self) -> Result<bool, PageError> {
        unreachable!("document_set_cookies")
    }
    async fn posts(
        &self,
    ) -> Result<tokio::sync::watch::Receiver<crate::actions::Posts>, crate::actions::PageError>
    {
        unreachable!("posts")
    }
    async fn visit(&mut self, _: &str, _: tokio::time::Instant) -> Result<(), PageError> {
        unreachable!("visit")
    }
    async fn snapshot(&self, _: usize, _: Instant) -> Result<Bytes, PageError> {
        unreachable!("snapshot")
    }
    /// Only a click's aim: its target's box, and the view's size.
    async fn read(&self, expression: &str) -> Result<serde_json::Value, PageError> {
        let at = expression
            .find("querySelector(")
            .expect("only a click's aim is read")
            + "querySelector(".len();
        let selector: String = serde_json::Deserializer::from_str(&expression[at..])
            .into_iter()
            .next()
            .unwrap()
            .unwrap();
        self.did(format!("click {selector}"))?;
        Ok(serde_json::json!([400.0, 300.0, 100.0, 40.0, 800.0, 600.0]))
    }
}

#[async_trait]
impl RenderPage for Opened {
    async fn close(self: Box<Self>) {}
    async fn goto(&mut self, url: &str, _: Instant) -> Result<(), ScrapeError> {
        self.page.run.lock().unwrap().url = Some(url.to_string());
        self.commit(url);
        if self.page.loading {
            return Ok(());
        }
        for url in std::iter::once(url).chain(self.page.requests.iter().copied()) {
            self.load(url, false).await;
        }
        // Its script goes to the next document, which commits at the address it asked, whatever
        // reply the relay gave it there.
        if let Some(next) = self.page.goes_to {
            self.load(next, true).await;
            self.commit(next);
        }
        let _ = self.tell.send(PageEvent::DomContentLoaded);
        let _ = self.tell.send(PageEvent::Loaded);
        Ok(())
    }
    async fn add_page_script(&mut self, source: &str) -> Result<(), ScrapeError> {
        self.page
            .run
            .lock()
            .unwrap()
            .page_scripts
            .push(source.into());
        Ok(())
    }
}

fn ctx(origin: &str) -> FetchContext {
    let job = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole",
        "url": format!("{origin}/x"), "site": {"origin": origin, "template": null}, "proxy": {"id": "local", "kind": "local", "url": null},
        "route": {"state": "new"}, "capture_session": false, "actions": [], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    FetchContext {
        job,
        session: None,
        claimed_at_ms: 0,
        clock: nr_shared::time::Clock::simulated(0),
        files: Vec::new(),
        deadline: tokio::time::Instant::now() + Duration::from_secs(30),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

/// A step asked to capture a session (no plan asks a light step to).
fn capturing(origin: &str) -> FetchContext {
    let mut ctx = ctx(origin);
    ctx.job.capture_session = true;
    ctx
}

/// The light engine's settings, the relay's CA files written to `dir`.
fn config(dir: &std::path::Path) -> LightConfig {
    let (ca_cert, ca_key) = (dir.join("ca.pem"), dir.join("ca.key"));
    std::fs::write(&ca_cert, &CA.0).unwrap();
    std::fs::write(&ca_key, &CA.1).unwrap();
    LightConfig {
        relay: Some(RelayConfig {
            host: "127.0.0.1".into(),
            ca_cert,
            ca_key,
        }),
    }
}

/// The engine's steps and warm origins in these tests: eight steps.
fn sizes() -> LightSizes {
    LightSizes {
        steps: nr_testing::machine::places(8),
        connections: 1 << 20,
    }
}

/// A light engine that judges by the base seed.
fn light(http: &Http, renderer: Option<&Page>) -> Equipped<LightEngine> {
    light_judging_by(http, renderer, crate::judge::judges::base())
}

/// A light engine that judges by `judge`.
fn light_judging_by(http: &Http, renderer: Option<&Page>, judge: Judge) -> Equipped<LightEngine> {
    let renderer = renderer.map(|r| Box::new(r.clone()) as Box<dyn Renderer>);
    let dir = tempfile::tempdir().unwrap();
    let engine = LightEngine::new(http.clone(), renderer, config(dir.path()), sizes()).unwrap();
    Equipped::new(engine, judge, crate::actions::Programs::default())
}

fn article() -> Vec<String> {
    article_of(3000)
}

/// An article followed by `rows` rows.
fn article_of(rows: usize) -> Vec<String> {
    let para = "<p>".to_string() + &"Lorem ipsum dolor sit amet consectetur. ".repeat(20) + "</p>";
    let html = format!(
        "<html><head><script src=a.js></script></head><body><article>{}</article>{}</body></html>",
        para.repeat(5),
        r#"<div class="row"><h3>t</h3></div><section class="box"><h2>t</h2></section>"#
            .repeat(rows)
    );
    split(&html, 900)
}

fn split(html: &str, size: usize) -> Vec<String> {
    html.as_bytes()
        .chunks(size)
        .map(|c| String::from_utf8(c.to_vec()).unwrap())
        .collect()
}

const SHELL: &str = "<html><body><div id=root></div><script src=app.js></script></body></html>";
const CHALLENGE: &str = "<html><head><title>Just a moment...</title><script src=/c.js></script></head><body></body></html>";
const PAGE: &str = "https://a.com/x";

/// A shell site whose page is rendered into an article.
fn shell_site() -> (Http, Page) {
    (
        Http::default().reply(PAGE, html(&[SHELL.into()])),
        Page::new(article().concat(), Vec::new()),
    )
}

/// The page's whole document (what its engine held of it, then the rest).
async fn body(page: &mut FetchedPage) -> Vec<u8> {
    let held = page.judged.take().map_or_else(
        || Held {
            chunks: Vec::new(),
            ended: false,
            judgement: None,
        },
        |judged| judged.held,
    );
    let rest = std::mem::replace(&mut page.body, futures::stream::empty().boxed());
    crate::engine::whole(held, rest)
        .await
        .unwrap_or_else(|_| panic!("body error"))
        .to_vec()
}

fn reason(result: Result<FetchedPage, ScrapeError>) -> FailureReason {
    match result {
        Err(ScrapeError::Failed(f)) => f.reason,
        Err(other) => panic!("unexpected error {other:?}"),
        Ok(_) => panic!("expected a failure"),
    }
}

/// What a step's error comes to, as the runtime takes it.
fn failed_as(result: Result<FetchedPage, ScrapeError>) -> FailureReason {
    match result {
        Err(err) => err.failure(crate::judge::outcome::Attempt::default()).reason,
        Ok(_) => panic!("expected a failure"),
    }
}

#[tokio::test]
async fn static_document_streams_whole_with_its_inspection_under_way() {
    // Longer than what is held back to judge it.
    let chunks = article_of(20_000);
    let whole = chunks.concat();
    let http = Http::default().reply(PAGE, html(&chunks));
    let renderer = Page::new("unused", Vec::new());
    let engine = light(&http, Some(&renderer));
    let mut page = engine.fetch(&capturing("https://a.com")).await.unwrap();

    // Judged at the most that is held back: only its start was held and inspected.
    let crate::judge::Judged { held } = page.judged.take().expect("handed on judged");
    assert_eq!((held.judgement.as_ref(), held.ended), (None, false));
    assert!(
        held.bytes() > 0 && held.bytes() < whole.len() / 2,
        "held {} of {}",
        held.bytes(),
        whole.len()
    );
    assert!(!renderer.rendered());

    // Nothing is lost or repeated.
    let rest = body(&mut page).await;
    assert_eq!([held.chunks.concat(), rest].concat(), whole.as_bytes());
    // Light creates no session, even asked: only a browser does.
    assert!(page.session.is_none());
}

#[tokio::test]
async fn shell_is_rendered_from_the_document_already_fetched() {
    // A shell (scripts, no text) in many chunks: the whole download reaches the renderer.
    let shell = format!(
        "<html><head>{}</head><body><div id=root></div></body></html>",
        "<script src=/chunk.js></script>".repeat(200)
    );
    let mut reply = html(&split(&shell, 500));
    if let Reply::Ok {
        headers, final_url, ..
    } = &mut reply
    {
        headers.insert(CONTENT_ENCODING, HeaderValue::from_static("br"));
        headers.insert(SET_COOKIE, HeaderValue::from_static("sid=1"));
        *final_url = Some("https://a.com/landed".into());
    }
    let http = Http::default()
        .reply(PAGE, reply)
        .reply("https://a.com/chunk.js", html(&["1".into()]));
    let rendered = article().concat();
    let page = Page::new(rendered.clone(), vec!["https://a.com/chunk.js"]);
    let engine = light(&http, Some(&page));
    let mut fetched = engine.fetch(&capturing("https://a.com")).await.unwrap();

    // The document went out once, as the client's navigation.
    let sent = http.sent();
    let asked: Vec<_> = sent
        .iter()
        .map(|r| (r.method.clone(), r.url.as_str(), r.requester))
        .collect();
    assert_eq!(
        asked,
        vec![
            (Method::GET, PAGE, Requester::Navigation),
            (Method::GET, "https://a.com/chunk.js", Requester::Page),
        ]
    );
    assert!(sent[1].headers.get(USER_AGENT).is_none());
    // The renderer loaded the final URL through its relay and got that document, whole, from
    // memory, its wire headers cleaned and its cookies kept, with the session's cookies to put in.
    {
        let run = page.run.lock().unwrap();
        assert_eq!(run.url.as_deref(), Some("https://a.com/landed"));
        assert!(
            run.proxy
                .as_deref()
                .unwrap()
                .starts_with("http://127.0.0.1:")
        );
        assert_eq!(run.cookies, vec![session_cookie()]);
        // A renderer that lays nothing out runs each observer's callback in a task of its own, and
        // each idle callback at the page's next idle moment.
        assert_eq!(run.page_scripts, vec![CORRECTIONS.to_string()]);
        let (status, headers, doc) = &run.loads[0];
        assert_eq!((*status, doc.as_ref()), (200, shell.as_bytes()));
        assert!(headers.get(CONTENT_ENCODING).is_none());
        assert_eq!(headers[SET_COOKIE], "sid=1");
        assert_eq!(headers[CONTENT_TYPE], "text/html");
        assert_eq!(run.loads[1].2, Bytes::from_static(b"1"));
    }

    // The rendered document was inspected in full while it was judged, and goes on with that
    // judgement.
    let judged = fetched.judged.as_ref().expect("handed on judged");
    assert_eq!(judged.held.bytes(), rendered.len());
    assert_eq!(
        (judged.held.judgement.as_ref(), judged.held.ended),
        (None, true)
    );
    assert_eq!(body(&mut fetched).await, rendered.as_bytes());
    // Nor does a rendered page leave one.
    assert!(fetched.session.is_none());
}

#[tokio::test]
async fn a_rendered_page_is_handed_over_with_its_frames_read_into_it() {
    let (http, page) = shell_site();
    let rendered = page.html.clone();
    let framed = rendered.replace(
        "</article>",
        r#"<iframe srcdoc="<p>Read our reviews</p>"></iframe></article>"#,
    );
    let page = Page {
        framed: Some(framed.clone()),
        ..page
    };
    let mut fetched = light(&http, Some(&page))
        .fetch(&ctx("https://a.com"))
        .await
        .unwrap();

    // Its own document alone was judged.
    let judged = fetched.judged.as_ref().expect("handed on judged");
    assert_eq!(
        (judged.held.judgement.as_ref(), judged.held.ended),
        (None, true)
    );
    assert_eq!(body(&mut fetched).await, framed.as_bytes());
    let given = usize::try_from(nr_shared::tasks::TRAFFIC_LIMIT_BYTES).unwrap();
    assert_eq!(page.run.lock().unwrap().framed_within, vec![given]);
}

#[tokio::test]
async fn a_steps_traffic_is_its_document_and_every_request_its_page_sent_with_their_replies() {
    let http = Http::default()
        .reply(PAGE, html(&split(SHELL, 20)))
        .reply("https://a.com/app.js", html(&["1".repeat(500)]));
    let page = Page::new(article().concat(), vec!["https://a.com/app.js"]);
    let engine = light(&http, Some(&page));
    let ctx = ctx("https://a.com");
    let mut fetched = engine.fetch(&ctx).await.unwrap();
    body(&mut fetched).await;

    // The document and the page's script went through the step's session, each counted as the
    // client was handed it and as its reply came back whole: as a step's session sending them
    // again counts them.
    let sent = http.sent();
    assert_eq!(sent.len(), 2);
    let recount = self::ctx("https://a.com");
    let connections = http.connections().unwrap();
    let session = identity::open(&recount, &http, connections.as_ref())
        .unwrap()
        .session;
    for req in sent {
        let resp = session.send(req).await.unwrap();
        resp.body.for_each(|_| async {}).await;
    }
    assert!(recount.traffic.bytes() > SHELL.len() as u64 + 500);
    assert_eq!(ctx.traffic.bytes(), recount.traffic.bytes());
}

#[tokio::test(start_paused = true)]
async fn a_step_with_actions_renders_a_whole_page_and_acts_on_it() {
    let http = Http::default().reply(PAGE, html(&article()));
    let page = Page::new(article().concat(), Vec::new());
    let engine = light(&http, Some(&page));
    // The light scraper declares the verbs its renderer runs.
    assert_eq!(engine.declaration().acts(), [Verb::Click]);
    let mut ctx = ctx("https://a.com");
    ctx.job.actions = vec![nr_shared::model::Action::Click {
        selector: "#more".into(),
        optional: false,
    }];
    let mut fetched = engine.fetch(&ctx).await.unwrap();

    // Whole as sent, it was rendered to be acted on, from the document already fetched (sent once),
    // and taken after the action.
    assert_eq!(http.sent().len(), 1);
    assert!(page.rendered());
    assert_eq!(page.acted(), ["click #more"]);
    assert_eq!(body(&mut fetched).await, article().concat().as_bytes());
}

#[tokio::test]
async fn a_render_is_taken_only_with_the_sessions_local_storage_in_it() {
    let mut state = SessionState::default();
    state.local_storage.insert(
        "https://a.com".to_string(),
        std::collections::BTreeMap::from([("k".to_string(), "v".to_string())]),
    );
    let session = Arc::new(crate::interfaces::bundle::SessionBundle::new(
        "https://a.com",
        0,
        SessionCapture {
            identity: (*identity::built_in()).clone(),
            asked_hints: BTreeMap::default(),
            state,
        },
    ));
    let set = serde_json::json!(["https://a.com", {"failed": []}]);
    let refused = serde_json::json!(["https://a.com", {"failed": [{"key": "k", "why": "QuotaExceededError"}]}]);
    for (report, failed) in [(Some(set), false), (Some(refused), true), (None, true)] {
        let (http, mut page) = shell_site();
        page.storage_report = report;
        let mut ctx = ctx("https://a.com");
        ctx.session = Some(session.clone());
        let done = light(&http, Some(&page)).fetch(&ctx).await;
        if !failed {
            done.unwrap();
            continue;
        }
        match done {
            Err(err @ ScrapeError::Engine { .. }) => {
                let f = err.failure(crate::judge::outcome::Attempt::default());
                assert_eq!(f.reason, FailureReason::Engine);
                assert!(f.message.contains("session localStorage"), "{}", f.message);
            }
            other => panic!("not a step failure: {:?}", other.map(drop)),
        }
    }
}

#[tokio::test]
async fn the_relay_closes_with_the_render() {
    let (http, page) = shell_site();
    light(&http, Some(&page))
        .fetch(&ctx("https://a.com"))
        .await
        .unwrap();
    let proxy = page.run.lock().unwrap().proxy.clone().unwrap();
    let client = reqwest::Client::builder()
        .proxy(reqwest::Proxy::all(&proxy).unwrap())
        .build()
        .unwrap();
    let late = client.get("http://a.com/late.js").send().await;
    assert!(
        late.as_ref().map_or(true, |r| r.status() == 502),
        "{late:?}"
    );
    assert_eq!(http.sent().len(), 1, "nothing went out after the render");
}

#[tokio::test]
async fn a_renderer_needs_the_relay() {
    let mut cfg = config(tempfile::tempdir().unwrap().path());
    cfg.relay = None;
    let renderer = Box::new(Page::new("", Vec::new())) as Box<dyn Renderer>;
    let err = LightEngine::new(Http::default(), Some(renderer), cfg.clone(), sizes())
        .expect_err("refused");
    assert!(err.to_string().contains("light.relay"), "{err}");
    // Without a renderer nothing needs it.
    LightEngine::new(Http::default(), None, cfg, sizes()).unwrap();
}

#[tokio::test]
async fn shell_without_a_renderer_needs_a_heavier_scraper() {
    let (http, _) = shell_site();
    assert_eq!(
        reason(light(&http, None).fetch(&ctx("https://a.com")).await),
        FailureReason::RenderFailed
    );
}

/// A render come to rest still a shell goes on with its judgement, as a browser's page does.
#[tokio::test]
async fn a_render_at_rest_still_a_shell_goes_on_judged_incomplete_the_sites() {
    let (http, _) = shell_site();
    let page = Page::new(SHELL, Vec::new());
    let fetched = light(&http, Some(&page))
        .fetch(&ctx("https://a.com"))
        .await
        .unwrap();
    assert!(page.rendered());
    let judged = fetched.judged.as_ref().expect("handed on judged");
    let judgement = judged.held.judgement.as_ref().expect("a judgement");
    assert_eq!(judgement.means, Means::Incomplete);
    assert!(!crate::judge::outcome::delivered(
        fetched.status,
        Some(judgement)
    ));
    let failure = crate::judge::judges::base()
        .outcome(
            crate::judge::outcome::Replied {
                status: fetched.status,
                headers: &fetched.headers,
                judgement: Some(judgement),
                blank: judged.held.is_blank(),
                unshown: None,
            },
            crate::judge::outcome::Attempt {
                for_page: true,
                ..Default::default()
            },
        )
        .unwrap_err();
    assert_eq!(
        failure.reason,
        FailureReason::NotWhole,
        "{}",
        failure.message
    );
}

#[tokio::test]
async fn a_render_whose_document_goes_away_under_its_read_needs_a_heavier_scraper() {
    let (http, _) = shell_site();
    let page = Page {
        moves: true,
        ..Page::new(article().concat(), Vec::new())
    };
    let failed = light(&http, Some(&page)).fetch(&ctx("https://a.com")).await;
    let Err(ScrapeError::Failed(f)) = failed else {
        panic!("expected a step failure");
    };
    assert_eq!(f.reason, FailureReason::RenderFailed);
    assert_eq!(
        f.message,
        "the page went to another document while it was read (read document: gone)"
    );
}

#[tokio::test(start_paused = true)]
async fn a_render_still_loading_at_its_time_fails_naming_the_rule() {
    let (http, _) = shell_site();
    let page = Page {
        loading: true,
        ..Page::new(article().concat(), Vec::new())
    };
    let started = Instant::now();
    let failed = light(&http, Some(&page)).fetch(&ctx("https://a.com")).await;
    let cap = crate::judge::judges::base().set().ready().most();
    assert_eq!(started.elapsed(), cap, "at its cap, not later");
    let Err(ScrapeError::Failed(f)) = failed else {
        panic!("expected a step failure");
    };
    assert_eq!(f.reason, FailureReason::NotWhole);
    assert_eq!(
        f.waited_on.as_deref(),
        Some(&nr_shared::model::WaitedOn::Site)
    );
    assert_eq!(
        f.message,
        format!(
            "page still incomplete when its time to become ready ({0} ms) ran out, {0} ms after \
             its first document's commit: rule `live-document-loading` still held (document_loaded false)",
            cap.as_millis()
        )
    );
}

/// The page's time is up with it still loading: the step fails there, and nothing more is done on
/// the page.
#[tokio::test(start_paused = true)]
async fn a_render_still_loading_at_its_time_is_not_acted_on() {
    let (http, _) = shell_site();
    let page = Page {
        loading: true,
        ..Page::new(article().concat(), Vec::new())
    };
    let mut ctx = ctx("https://a.com");
    ctx.job.actions = vec![nr_shared::model::Action::Click {
        selector: "#more".into(),
        optional: false,
    }];
    let started = Instant::now();
    let failed = light(&http, Some(&page)).fetch(&ctx).await;
    let cap = crate::judge::judges::base().set().ready().most();
    assert_eq!(started.elapsed(), cap, "at its cap, not later");
    assert_eq!(reason(failed), FailureReason::NotWhole);
    assert!(page.acted().is_empty(), "{:?}", page.acted());
}

/// A page still loading at its time whose main thread answers no read of it is the site's page not
/// whole, named by what held it, not a render the engine could not make.
#[tokio::test(start_paused = true)]
async fn a_render_still_loading_at_its_time_that_answers_no_read_is_not_whole() {
    let (http, _) = shell_site();
    let page = Page {
        loading: true,
        busy: true,
        ..Page::new(article().concat(), Vec::new())
    };
    let started = Instant::now();
    let failed = light(&http, Some(&page)).fetch(&ctx("https://a.com")).await;
    let cap = crate::judge::judges::base().set().ready().most();
    let waited = cap + ready::READ_TIME;
    assert_eq!(started.elapsed(), waited, "the page's time and the read's");
    let Err(ScrapeError::Failed(f)) = failed else {
        panic!("expected a step failure");
    };
    assert_eq!(f.reason, FailureReason::NotWhole);
    assert_eq!(
        f.message,
        format!(
            "page still incomplete when its time to become ready ({} ms) ran out, {} ms after \
             its first document's commit: rule `live-document-loading` still held (document_loaded false)",
            cap.as_millis(),
            waited.as_millis()
        )
    );
}

/// A page at rest whose main thread then answers no read of it is a render the engine could not
/// make.
#[tokio::test(start_paused = true)]
async fn a_render_at_rest_that_answers_no_read_needs_a_heavier_scraper() {
    let (http, _) = shell_site();
    let page = Page {
        busy: true,
        ..Page::new(article().concat(), Vec::new())
    };
    let started = Instant::now();
    let failed = light(&http, Some(&page)).fetch(&ctx("https://a.com")).await;
    let cap = crate::judge::judges::base().set().ready().most();
    assert_eq!(
        started.elapsed(),
        cap + ready::READ_TIME,
        "the page's time and the read's"
    );
    let Err(ScrapeError::Failed(f)) = failed else {
        panic!("expected a step failure");
    };
    assert_eq!(f.reason, FailureReason::RenderFailed);
    assert_eq!(f.message, "the page responded to nothing past its time");
}

#[tokio::test(start_paused = true)]
async fn a_render_still_loading_near_the_steps_deadline_fails_in_the_steps_time() {
    let (http, _) = shell_site();
    let page = Page {
        loading: true,
        ..Page::new(article().concat(), Vec::new())
    };
    let mut ctx = ctx("https://a.com");
    ctx.deadline = Instant::now() + Duration::from_secs(6);
    let started = Instant::now();
    let failed = light(&http, Some(&page)).fetch(&ctx).await;
    // Watched until the time to read the page is all that is left.
    assert_eq!(started.elapsed(), Duration::from_secs(6) - ready::READ_TIME);
    let Err(ScrapeError::Failed(f)) = failed else {
        panic!("expected a step failure");
    };
    assert_eq!(f.reason, FailureReason::Timeout);
    assert!(
        f.message.starts_with(
            "page still incomplete when the step's time ran out, 5000 ms after its first \
             document's commit: rule `live-document-loading` still held"
        ),
        "{}",
        f.message
    );
}

/// A reply to one of a rendered page's own data requests.
fn data(status: u16, headers: &[(&'static str, &'static str)], body: &str) -> Reply {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.insert(*name, HeaderValue::from_static(value));
    }
    Reply::Ok {
        status,
        headers: map,
        final_url: None,
        chunks: vec![body.to_string()],
    }
}

#[tokio::test]
async fn an_own_request_of_a_rendered_page_reaches_the_judge_and_a_rule_of_it_decides() {
    let rules = r#"
- id: own-data-refused-with-a-reason
  means: blocked
  of: own-request
  when:
    - status: 403
    - header: { name: x-refused }
    - cookie: { is: refusal }
    - body: { matches: '"refused"\s*:\s*true' }
"#;
    let judge = || crate::judge::judges::layered(&[("rules.yaml", rules)]);
    let refusal = [("x-refused", "1"), ("set-cookie", "refusal=1; Path=/")];
    let site = |items: Reply| {
        Http::default()
            .reply(PAGE, html(&[SHELL.into()]))
            .reply("https://a.com/api/items", items)
            .reply(
                "https://a.com/api/prices",
                data(403, &[], r#"{"error": 1}"#),
            )
    };
    let renderer = || {
        Page::new(
            article().concat(),
            vec!["https://a.com/api/prices", "https://a.com/api/items"],
        )
    };

    // The relay told the request's end with the site's reply.
    let http = site(data(403, &refusal, r#"{"refused": true}"#));
    let engine = light_judging_by(&http, Some(&renderer()), judge());
    let ctx = ctx("https://a.com");
    let page = engine.fetch(&ctx).await.unwrap();
    let judgement = page
        .judged
        .as_ref()
        .unwrap()
        .held
        .judgement
        .clone()
        .unwrap();
    assert_eq!(
        (judgement.rule.as_str(), judgement.means),
        ("own-data-refused-with-a-reason", Means::Blocked)
    );
    assert_eq!(
        ctx.notes.noted().verdict().and_then(|v| v.rule).as_deref(),
        Some("own-data-refused-with-a-reason")
    );

    // Refused with another body, the rule does not hold: the page is whole.
    let http = site(data(403, &refusal, r#"{"refused": false}"#));
    let engine = light_judging_by(&http, Some(&renderer()), judge());
    let page = engine.fetch(&self::ctx("https://a.com")).await.unwrap();
    assert_eq!(page.judged.as_ref().unwrap().held.judgement, None);
}

#[tokio::test]
async fn a_rendered_page_is_judged_by_the_reply_of_the_document_its_script_went_to() {
    // The shell's script goes to the results' address, which the site sends to its check page with
    // a 429.
    const NEXT: &str = "https://a.com/x?sei=1";
    const SORRY: &str = "https://a.com/sorry/index?continue=https://a.com/x";
    let mut refused = html(&[
        "<html><body><p>Our systems have detected unusual traffic.</p></body></html>".into(),
    ]);
    if let Reply::Ok {
        status, final_url, ..
    } = &mut refused
    {
        *status = 429;
        *final_url = Some(SORRY.into());
    }
    let http = Http::default()
        .reply(PAGE, html(&[SHELL.into()]))
        .reply(NEXT, refused);
    let mut page = Page::new(
        "<html><body><p>Our systems have detected unusual traffic.</p></body></html>",
        Vec::new(),
    );
    page.goes_to = Some(NEXT);
    let ctx = ctx("https://a.com");
    let fetched = light(&http, Some(&page)).fetch(&ctx).await.unwrap();

    // The second document went out through the step's session as the page's request, and the page
    // was answered at its own address.
    let sent: Vec<_> = http
        .sent()
        .iter()
        .map(|r| (r.url.clone(), r.requester))
        .collect();
    assert_eq!(
        sent,
        vec![
            (PAGE.to_string(), Requester::Navigation),
            (NEXT.to_string(), Requester::Page),
        ]
    );
    assert_eq!(page.run.lock().unwrap().loads.last().unwrap().0, 429);

    // Judged by that document's reply as the relay got it.
    let judgement = fetched
        .judged
        .as_ref()
        .unwrap()
        .held
        .judgement
        .clone()
        .unwrap();
    assert_eq!(
        (judgement.rule.as_str(), judgement.means),
        ("check-address-429", Means::Blocked)
    );
    assert_eq!((fetched.status, fetched.final_url.as_str()), (429, SORRY));
    assert_eq!(fetched.headers[CONTENT_TYPE], "text/html");
}

#[tokio::test]
async fn challenge_page_is_never_rendered() {
    let http = Http::default().reply(PAGE, html(&[CHALLENGE.into()]));
    let page = Page::new(article().concat(), Vec::new());
    let mut fetched = light(&http, Some(&page))
        .fetch(&ctx("https://a.com"))
        .await
        .unwrap();
    // Handed on as it is, with its judgement, for the judge to say what it comes to.
    assert!(!page.rendered());
    assert!(fetched.judged.is_some());
    assert_eq!(body(&mut fetched).await, CHALLENGE.as_bytes());
}

#[tokio::test]
async fn a_reply_the_engine_has_no_use_judging_goes_on_unjudged() {
    // A status that is no page, and a session step's reply.
    let mut not_found = html(&article());
    if let Reply::Ok { status, .. } = &mut not_found {
        *status = 404;
    }
    let http = Http::default().reply(PAGE, not_found);
    let engine = light(&http, None);
    let mut page = engine.fetch(&ctx("https://a.com")).await.unwrap();
    assert!(page.judged.is_none() && page.status == 404);
    assert_eq!(body(&mut page).await, article().concat().as_bytes());

    let http = Http::default().reply(PAGE, html(&article()));
    let engine = light(&http, None);
    let mut reply = ctx("https://a.com");
    reply.job.delivers = Delivers::Reply;
    assert!(engine.fetch(&reply).await.unwrap().judged.is_none());
}

/// A reply that is no page is fetched whole as it came, never rendered nor held to be judged as a
/// document, and handed on as its kind.
#[tokio::test]
async fn a_pdf_is_fetched_as_its_kind_and_never_rendered() {
    const PDF: &str = "%PDF-1.7\n1 0 obj << /Type /Catalog >> endobj\n";
    for content_type in [Some("application/pdf"), None] {
        let mut reply = data(200, &[], PDF);
        if let (Reply::Ok { headers, .. }, Some(named)) = (&mut reply, content_type) {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(named));
        }
        let http = Http::default().reply(PAGE, reply);
        let renderer = Page::new(article().concat(), Vec::new());
        let mut page = light(&http, Some(&renderer))
            .fetch(&ctx("https://a.com"))
            .await
            .unwrap();
        assert!(!renderer.rendered(), "{content_type:?}");
        assert!(page.judged.is_none());
        assert_eq!(page.content.kind, crate::content::Kind::Pdf);
        assert_eq!(page.content.content_type, "application/pdf");
        assert_eq!(body(&mut page).await, PDF.as_bytes());
    }
}

/// Owner, 2026-12-08: a reply taken as it was sent, which nothing parses, has its document whole
/// and parsed at its body's end, not at its head: a body that trickles in past the step's bound
/// makes it late.
#[tokio::test]
async fn a_reply_taken_as_sent_is_its_document_parsed_at_its_bodys_end() {
    const PDF: &str = "%PDF-1.7\n1 0 obj << /Type /Catalog >> endobj\n";
    let pdf = data(200, &[("content-type", "application/pdf")], PDF);
    // Longer than what is held back to judge it, and a page whose whole body was held.
    for (reply, held_whole) in [
        (html(&article_of(20_000)), false),
        (pdf, false),
        (html(&[article().concat()]), true),
    ] {
        let http = Http::default().reply(PAGE, reply);
        let renderer = Page::new("unused", Vec::new());
        let ctx = ctx("https://a.com");
        let mut page = light(&http, Some(&renderer)).fetch(&ctx).await.unwrap();
        assert!(!renderer.rendered());
        let noted = ctx.notes.noted();
        assert!(noted.document_came, "its reply's head came");
        assert_eq!(
            noted.document_parsed.is_some(),
            held_whole,
            "parsed once its body came whole"
        );
        body(&mut page).await;
        assert!(ctx.notes.noted().document_parsed.is_some(), "its body read");
    }
}

/// A rendered page's document is parsed at the renderer's DOMContentLoaded, as a browser's.
#[tokio::test]
async fn a_rendered_document_is_parsed_at_the_renderers_dom_content_loaded() {
    let (http, page) = shell_site();
    let ctx = ctx("https://a.com");
    light(&http, Some(&page)).fetch(&ctx).await.unwrap();
    assert!(page.rendered());
    assert!(ctx.notes.noted().document_parsed.is_some());
}

/// A document the renderer never finishes parsing is never parsed, its reply's head come though.
#[tokio::test(start_paused = true)]
async fn a_rendered_document_never_parsed_is_not() {
    let (http, _) = shell_site();
    let page = Page {
        loading: true,
        ..Page::new(article().concat(), Vec::new())
    };
    let ctx = ctx("https://a.com");
    let failed = light(&http, Some(&page)).fetch(&ctx).await;
    assert_eq!(reason(failed), FailureReason::NotWhole);
    let noted = ctx.notes.noted();
    assert!(noted.document_came && noted.document_parsed.is_none());
}

/// A warm route's step on `origin`.
fn warm(origin: &str) -> FetchContext {
    let mut ctx = ctx(origin);
    ctx.job.route = nr_shared::model::Route::Warm {
        instance: "light-a-1".into(),
    };
    ctx
}

/// A step of the session stored under `storage_key`, on `origin`.
fn of_session(origin: &str, storage_key: &str) -> FetchContext {
    let mut ctx = ctx(origin);
    ctx.job.route = nr_shared::model::Route::Session(nr_shared::model::SessionRef {
        storage_key: storage_key.into(),
        scraper: nr_shared::model::ScraperKind::from_static("heavy-a"),
        created_at_ms: 0,
        expires_at_ms: u64::MAX,
        proven: false,
    });
    ctx.session = Some(Arc::new(crate::interfaces::bundle::SessionBundle::new(
        origin,
        0,
        SessionCapture {
            identity: (*identity::built_in()).clone(),
            asked_hints: BTreeMap::default(),
            state: SessionState::default(),
        },
    )));
    ctx
}

/// A new visitor's connections are its origin's warm state once its step went well, listed until
/// a warm route takes them; a step that failed keeps none.
#[tokio::test(start_paused = true)]
async fn a_new_visitors_connections_are_kept_as_its_origins_warm_state_once_it_went_well() {
    let http = Http::default()
        .reply(PAGE, html(&article()))
        .reply("https://b.com/x", html(&article()));
    let engine = light(&http, None);

    let failed = engine.fetch(&ctx("https://b.com")).await.unwrap();
    drop(failed);
    assert!(engine.warm().is_empty(), "a step that failed keeps none");
    let mut page = engine.fetch(&ctx("https://a.com")).await.unwrap();
    assert!(engine.warm().is_empty(), "not until it went well");
    page.release.take().unwrap().finish(true);
    // Warm on its origin through the exit its step went out through, the local seed, since the step
    // was claimed.
    let listed = vec![WarmKey {
        origin: "https://a.com".into(),
        exit: ctx("https://a.com").job.proxy,
    }];
    assert_eq!(engine.warm(), listed);

    let mut page = engine.fetch(&warm("https://a.com")).await.unwrap();
    assert!(engine.warm().is_empty(), "taken while its step runs");
    page.release.take().unwrap().finish(true);
    assert_eq!(engine.warm(), listed, "kept again once it went well");
}

/// A warm route's document goes out on the connections kept, never on new ones in their place:
/// with them closed, the step is told it had no warm state, and the state is gone.
#[tokio::test(start_paused = true)]
async fn a_warm_route_runs_on_the_kept_connections_and_fails_once_they_closed() {
    let http = Http::default().reply(PAGE, html(&article()));
    let engine = light(&http, None);
    assert_eq!(
        reason(engine.fetch(&warm("https://a.com")).await),
        FailureReason::NoParkedPage,
        "the origin was not kept yet"
    );
    assert!(http.sent().is_empty(), "nothing sent");

    let new_visitor = ctx("https://a.com");
    let mut page = engine.fetch(&new_visitor).await.unwrap();
    assert_eq!(
        new_visitor.notes.noted().state,
        nr_shared::model::RouteState::New,
        "a new visitor's route"
    );
    page.release.take().unwrap().finish(true);
    let kept = warm("https://a.com");
    let mut page = engine.fetch(&kept).await.unwrap();
    assert_eq!(
        kept.notes.noted().state,
        nr_shared::model::RouteState::Warm,
        "the origin's kept connections"
    );
    assert_eq!(http.visitors(), 1, "no new connections made for it");
    assert!(http.sent()[1].kept_only, "its document only on them");
    page.release.take().unwrap().finish(true);

    http.close();
    assert_eq!(
        failed_as(engine.fetch(&warm("https://a.com")).await),
        FailureReason::NoParkedPage,
        "the connections kept were closed"
    );
    assert_eq!(http.sent().len(), 2, "nothing sent");
    assert!(engine.warm().is_empty(), "nor listed any longer");
}

/// A warm state lasts while one of its connections is open (r19: listed 8.5 minutes after its exits
/// had closed them, 60 warm routes ended `no_parked_page` at once): once the proxy or the site
/// closed the last, it is withdrawn, told by the close itself with no time passing, before any warm
/// route is planned on it, and nothing is sent to learn it.
#[tokio::test(start_paused = true)]
async fn a_kept_connection_the_peer_closes_withdraws_its_warm_state() {
    let http = Http::default().reply(PAGE, html(&article()));
    let engine = light(&http, None);
    let changes = engine.warm_changes();
    let mut page = engine.fetch(&ctx("https://a.com")).await.unwrap();
    page.release.take().unwrap().finish(true);
    changes.heard().await;
    assert_eq!(engine.warm().len(), 1, "listed while its connection is open");

    let at = Instant::now();
    http.close();
    let heard = tokio::time::timeout(Duration::from_secs(1), changes.heard()).await;
    assert!(heard.is_ok() && Instant::now() == at, "told at the close");
    assert!(engine.warm().is_empty(), "withdrawn");
    assert_eq!(http.sent().len(), 1, "nothing sent to learn it");
    assert_eq!(
        reason(engine.fetch(&warm("https://a.com")).await),
        FailureReason::NoParkedPage,
        "none kept"
    );
}

/// A session's steps go out on the connections its last step that went well kept, which no other
/// visitor takes, nor are they listed as a warm state.
#[tokio::test(start_paused = true)]
async fn a_sessions_steps_share_their_connections_and_no_other_visitor_takes_them() {
    let http = Http::default().reply(PAGE, html(&article()));
    let engine = light(&http, None);
    let mut page = engine
        .fetch(&of_session("https://a.com", "s1"))
        .await
        .unwrap();
    page.release.take().unwrap().finish(true);
    assert!(engine.warm().is_empty(), "a session's connections are its own");
    assert_eq!(
        reason(engine.fetch(&warm("https://a.com")).await),
        FailureReason::NoParkedPage
    );

    let mut page = engine.fetch(&ctx("https://a.com")).await.unwrap();
    page.release.take().unwrap().finish(true);
    assert_eq!(http.visitors(), 2, "a new visitor's are new");
    let mut page = engine
        .fetch(&of_session("https://a.com", "s1"))
        .await
        .unwrap();
    page.release.take().unwrap().finish(true);
    engine
        .fetch(&of_session("https://a.com", "s2"))
        .await
        .unwrap();
    assert_eq!(http.visitors(), 3, "the session's own again, another's new");
}

/// A page never rendered whose parses read how it looks is read whole, and the style sheets it
/// links to fetched through its session as the page would ask them, since nothing else loaded
/// them; one not had is left out and noted.
#[tokio::test(start_paused = true)]
async fn the_sheets_of_a_page_never_rendered_are_fetched_as_the_page_would() {
    let document = article().concat().replace(
        "<head>",
        r#"<head><link rel="stylesheet" href="/s.css"><link rel="stylesheet" href="/gone.css">"#,
    );
    let mut css = HeaderMap::new();
    css.insert(CONTENT_TYPE, HeaderValue::from_static("text/css"));
    let http = Http::default()
        .reply(PAGE, html(std::slice::from_ref(&document)))
        .reply(
            "https://a.com/s.css",
            Reply::Ok {
                status: 200,
                headers: css,
                final_url: None,
                chunks: vec!["p{color:red}".into()],
            },
        );
    let mut looks = ctx("https://a.com");
    looks.job.sheets = true;
    let mut page = light(&http, None).fetch(&looks).await.unwrap();
    assert_eq!(page.sheets.len(), 1);
    assert_eq!(page.sheets[0].url, "https://a.com/s.css");
    assert_eq!(page.sheets[0].body, "p{color:red}");
    assert_eq!(body(&mut page).await, document.as_bytes());
    let asked = http
        .sent()
        .into_iter()
        .find(|r| r.url == "https://a.com/s.css")
        .expect("the sheet was asked for");
    assert_eq!(asked.headers["sec-fetch-dest"], "style");
    assert_eq!(asked.headers["referer"], PAGE);
    let notes = looks.notes.noted().notes;
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].starts_with("style sheet https://a.com/gone.css left out: its request failed")
    );

    // A step none of whose parses reads how the page looks asks for no sheet.
    let http = Http::default().reply(PAGE, html(&[document]));
    let page = light(&http, None)
        .fetch(&ctx("https://a.com"))
        .await
        .unwrap();
    assert!(page.sheets.is_empty());
    assert_eq!(http.sent().len(), 1);
}

/// A rendered page's style sheets are those its relay brought the renderer: one the renderer's load
/// of failed, or that it never asked for, is left out and noted, never fetched again (owner,
/// 2026-12-08).
#[tokio::test(start_paused = true)]
async fn the_sheets_of_a_rendered_page_are_those_its_renderer_loaded() {
    let rendered = article().concat().replace(
        "<head>",
        r#"<head><link rel="stylesheet" href="/s.css"><link rel="stylesheet" href="/gone.css"><link rel="stylesheet" href="/never.css">"#,
    );
    let mut css = HeaderMap::new();
    css.insert(CONTENT_TYPE, HeaderValue::from_static("text/css"));
    // The site answers the sheet; `/gone.css` it never answers.
    let http = Http::default().reply(PAGE, html(&[SHELL.into()])).reply(
        "https://a.com/s.css",
        Reply::Ok {
            status: 200,
            headers: css,
            final_url: None,
            chunks: vec!["p{color:red}".into()],
        },
    );
    let renderer = Page::new(
        rendered,
        vec!["https://a.com/s.css", "https://a.com/gone.css"],
    );
    let mut looks = ctx("https://a.com");
    looks.job.sheets = true;
    let page = light(&http, Some(&renderer)).fetch(&looks).await.unwrap();
    assert!(renderer.rendered());
    assert_eq!(page.sheets.len(), 1);
    assert_eq!(page.sheets[0].url, "https://a.com/s.css");
    assert_eq!(page.sheets[0].body, "p{color:red}");
    // Each asked once, by the renderer; the one it did not ask for, never.
    let asked = |url: &str| http.sent().iter().filter(|r| r.url == url).count();
    assert_eq!(asked("https://a.com/s.css"), 1);
    assert_eq!(asked("https://a.com/gone.css"), 1);
    assert_eq!(asked("https://a.com/never.css"), 0);
    let notes: Vec<String> = looks
        .notes
        .noted()
        .notes
        .into_iter()
        .filter(|n| n.starts_with("style sheet "))
        .collect();
    assert_eq!(
        notes,
        [
            "style sheet https://a.com/gone.css left out: the page's request failed",
            "style sheet https://a.com/never.css left out: the page did not load it",
        ]
    );
}

#[test]
fn declared() {
    use crate::content::CONTENT;
    use strum::VariantArray as _;

    let plain = declaration(None);
    assert_eq!(plain.class(), Some(EngineClass::Http), "no renderer: plain HTTP");
    assert_eq!(
        plain.features(),
        [Feature::Proxy, Feature::Session, Feature::WarmPages]
    );
    assert_eq!(plain.outputs, vec![CONTENT]);
    assert_eq!(
        plain.kinds().len(),
        Kind::ALL.len(),
        "it fetches every kind"
    );
    assert!(plain.acts().is_empty());
    let rendering = declaration(Some(&verbs(Verb::VARIANTS)));
    assert_eq!(rendering.class(), Some(EngineClass::Light));
    assert!(rendering.features().contains(&Feature::Render));
    assert!(rendering.acts().contains(&Verb::Click));
    assert!(!rendering.acts().contains(&Verb::Reload));
    assert!(!rendering.acts().contains(&Verb::Visit));
}

#[test]
fn a_renderer_runs_no_reload_and_no_visit() {
    use strum::VariantArray as _;

    let verbs = verbs(Verb::VARIANTS);
    assert!(verbs.contains(&Verb::Click));
    assert!(!verbs.contains(&Verb::Reload));
    assert!(!verbs.contains(&Verb::Visit));
}
