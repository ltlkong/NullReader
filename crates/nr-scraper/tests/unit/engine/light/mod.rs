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
use nr_shared::model::{ExitBinding, FailureReason, Means, Verb, WarmKey};

use super::*;
use crate::engine::equipped::Equipped;
use crate::engine::live::{LivePage, PageEvent, PageEvents};
use crate::engine::ready;
use crate::interfaces::bundle::{BrowserIdentity, Cookie};
use crate::interfaces::bundle::{SessionCapture, SessionState};
use crate::interfaces::tool::{HttpSession, Requester};
use crate::interfaces::{NetError, Traffic};
use crate::judge::Judge;

const KEEP_ALIVE: Duration = Duration::from_secs(90);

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

    fn session(
        &self,
        _ctx: &FetchContext,
        _: &BrowserIdentity,
    ) -> Result<Arc<dyn HttpSession>, ScrapeError> {
        Ok(Arc::new(self.clone()))
    }

    fn keep_alive(&self) -> Duration {
        KEEP_ALIVE
    }
}

/// One CA for the test process (generating one is not free).
static CA: LazyLock<(String, String)> = LazyLock::new(crate::net::relay::made_ca::test_ca);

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
        let resp = asked.send().await.unwrap();
        let (status, headers) = (resp.status().as_u16(), resp.headers().clone());
        let body = resp.bytes().await.unwrap();
        self.page
            .run
            .lock()
            .unwrap()
            .loads
            .push((status, headers, body));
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

/// A click is recorded, its target found; the rest is not for this renderer.
#[async_trait]
impl crate::actions::Page for Opened {
    async fn click(&self, selector: &str) -> Result<(), PageError> {
        self.did(format!("click {selector}"))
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
        unreachable!("pointer_move")
    }
    async fn pointer_down(&self, _: f64, _: f64) -> Result<(), PageError> {
        unreachable!("pointer_down")
    }
    async fn pointer_up(&self, _: f64, _: f64) -> Result<(), PageError> {
        unreachable!("pointer_up")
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
    async fn read(&self, _: &str) -> Result<serde_json::Value, PageError> {
        unreachable!("read")
    }
}

#[async_trait]
impl RenderPage for Opened {
    async fn close(self: Box<Self>) {}
    async fn goto(&mut self, url: &str) -> Result<(), ScrapeError> {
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
        warm_origins: 1 << 20,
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
    let mut out = Vec::new();
    let mut document = page.take_document();
    while let Some(chunk) = document.next().await {
        out.extend_from_slice(&chunk.unwrap_or_else(|_| panic!("body error")));
    }
    out
}

fn reason(result: Result<FetchedPage, ScrapeError>) -> FailureReason {
    match result {
        Err(ScrapeError::Failed(f)) => f.reason,
        Err(other) => panic!("unexpected error {other:?}"),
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
    // memory, its headers cleaned, with the session's cookies to put in.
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
        assert!(headers.get(CONTENT_ENCODING).is_none() && headers.get(SET_COOKIE).is_none());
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
    // client was handed it and as its reply came back whole.
    let sent = http.sent();
    assert_eq!(sent.len(), 2);
    let recount = Traffic::default();
    let session = traffic::CountedSession::new(Arc::new(http.clone()), recount.clone());
    for req in sent {
        let resp = session.send(req).await.unwrap();
        resp.body.for_each(|_| async {}).await;
    }
    assert!(recount.bytes() > SHELL.len() as u64 + 500);
    assert_eq!(ctx.traffic.bytes(), recount.bytes());
}

#[tokio::test]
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
            identity: (*built_in_identity()).clone(),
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
        ctx.notes.noted().verdict.and_then(|v| v.rule).as_deref(),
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

#[tokio::test(start_paused = true)]
async fn origin_is_warm_only_after_success_and_while_the_connection_is_kept() {
    let http = Http::default()
        .reply(PAGE, html(&article()))
        .reply("https://b.com/x", html(&article()));
    let engine = light(&http, None);

    let failed = engine.fetch(&ctx("https://b.com")).await.unwrap();
    drop(failed);
    let mut page = engine.fetch(&ctx("https://a.com")).await.unwrap();
    page.release.take().unwrap().finish(true);
    // Warm on its origin through the exit its step went out through, the local seed, since the step
    // was claimed.
    assert_eq!(
        engine.warm(),
        vec![WarmKey {
            origin: "https://a.com".into(),
            exit: Some(ExitBinding {
                proxy: ctx("https://a.com").job.proxy.unwrap(),
                bound_at_ms: 0,
            }),
        }]
    );

    tokio::time::advance(KEEP_ALIVE).await;
    assert!(engine.warm().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_warm_route_on_a_kept_origin_is_told_warm_and_fails_on_one_not_kept() {
    let http = Http::default().reply(PAGE, html(&article()));
    let engine = light(&http, None);
    let warm = || {
        let mut ctx = ctx("https://a.com");
        ctx.job.route = nr_shared::model::Route::Warm {
            instance: "light-a-1".into(),
        };
        ctx
    };
    // Never run on a fresh connection in its place.
    assert_eq!(
        reason(engine.fetch(&warm()).await),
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
    let kept = warm();
    engine.fetch(&kept).await.unwrap();
    assert_eq!(
        kept.notes.noted().state,
        nr_shared::model::RouteState::Warm,
        "the origin's kept connection"
    );

    tokio::time::advance(KEEP_ALIVE).await;
    assert_eq!(
        reason(engine.fetch(&warm()).await),
        FailureReason::NoParkedPage,
        "no longer kept"
    );
}
