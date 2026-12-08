//! The relay proxy driven by a real HTTP client against a scripted session, on loopback sockets.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::sync::{Arc, Mutex};
use tokio::time::Instant;

use async_trait::async_trait;
use bytes::Bytes;
use futures::{FutureExt, StreamExt};
use http::header::{
    ACCEPT, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, COOKIE, HOST, SET_COOKIE, USER_AGENT,
};
use http::{HeaderMap, HeaderValue, Method};
use url::Url;

use super::made_ca::test_ca;
use super::*;
use crate::engine::requests::{PagePolicy, RequestPolicy};
use crate::engine::{MemoryBodies, ResourceStore};
use crate::interfaces::bundle::SessionState;
use crate::interfaces::tool::{HttpRequest, HttpResponse, HttpSession, Requester};
use crate::interfaces::{NetError, ScrapeError, Traffic};
use crate::net::accept::BrowserAddress;
use nr_shared::resources::{ResourceHeadStore, entry_key};
use nr_shared::time::Clock;
use nr_testing::resources::MemoryResourceHeadStore;

#[derive(Clone)]
enum Reply {
    Ok {
        status: u16,
        headers: HeaderMap,
        chunks: Vec<&'static str>,
    },
    Err,
    /// The session fails it so.
    Failed(NetError, &'static str),
    /// No reply ever comes.
    Never,
    /// A `200` whose head and first chunks come, its body's rest never.
    Opening(Vec<&'static str>),
    /// A `200` of `text/event-stream` whose head and first events come, and no end.
    Stream(Vec<&'static str>),
}

/// A `200` with `headers` whose head and first `chunks` come, its body's rest never.
fn opening(url: String, headers: HeaderMap, chunks: Vec<&'static str>) -> HttpResponse {
    HttpResponse {
        status: 200,
        headers,
        final_url: url,
        headers_at: Instant::now(),
        body: futures::stream::iter(chunks.into_iter().map(|c| Ok(Bytes::from(c))))
            .chain(futures::stream::pending())
            .boxed(),
    }
}

fn text(body: &'static str) -> Reply {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/plain"));
    Reply::Ok {
        status: 200,
        headers,
        chunks: vec![body],
    }
}

#[derive(Default)]
struct Log {
    replies: HashMap<String, Reply>,
    sent: Vec<HttpRequest>,
    /// The cookies its jar holds for any address.
    jar: Vec<(String, String)>,
}

/// A session answering scripted replies by URL and recording every request.
#[derive(Clone, Default)]
struct Session(Arc<Mutex<Log>>);

impl Session {
    fn reply(self, url: &str, reply: Reply) -> Self {
        self.0.lock().unwrap().replies.insert(url.into(), reply);
        self
    }

    fn sent(&self) -> Vec<HttpRequest> {
        self.0.lock().unwrap().sent.clone()
    }
}

#[async_trait]
impl HttpSession for Session {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        let reply = {
            let mut log = self.0.lock().unwrap();
            log.sent.push(req.clone());
            log.replies.get(&req.url).cloned().unwrap_or(Reply::Err)
        };
        match reply {
            Reply::Never => futures::future::pending().await,
            Reply::Opening(chunks) => Ok(opening(req.url, HeaderMap::new(), chunks)),
            Reply::Stream(events) => {
                let mut headers = HeaderMap::new();
                headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/event-stream"));
                Ok(opening(req.url, headers, events))
            }
            Reply::Failed(kind, message) => Err(ScrapeError::network(kind, message)),
            Reply::Err => Err(ScrapeError::network(
                NetError::ProxyConnect,
                "proxy http://user:secret@p.example:8080 refused",
            )),
            Reply::Ok {
                status,
                headers,
                chunks,
            } => Ok(HttpResponse {
                status,
                headers,
                final_url: req.url,
                headers_at: Instant::now(),
                body: futures::stream::iter(chunks.into_iter().map(|c| Ok(Bytes::from(c)))).boxed(),
            }),
        }
    }

    fn state(&self) -> Result<SessionState, ScrapeError> {
        Ok(SessionState::default())
    }

    fn cookies_for(&self, _: &str) -> Result<Vec<(String, String)>, ScrapeError> {
        Ok(self.0.lock().unwrap().jar.clone())
    }
}

struct Fixture {
    relay: Relay,
    ca_cert: String,
    /// The step's traffic: unbounded unless a test gives it a limit.
    traffic: Traffic,
}

fn fixture() -> Fixture {
    let (ca_cert, ca_key) = test_ca();
    Fixture {
        relay: Relay::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            &ca_cert,
            &ca_key,
            BrowserAddress::default(),
        )
        .unwrap(),
        ca_cert,
        traffic: Traffic::default(),
    }
}

const DOC: &str = "https://a.test/page";

/// The step's exit: what the session's failures name (`Reply::Err`).
const STEP_EXIT: &str = "http://user:secret@p.example:8080";

fn document(url: &str, body: &'static str) -> Document {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
    Document {
        url: Url::parse(url).unwrap(),
        status: http::StatusCode::OK,
        headers,
        body: Bytes::from_static(body.as_bytes()),
    }
}

/// A relay open for one render, with the render's request policy.
struct Opened {
    relay: proxy::OpenRelay,
    policy: Arc<PagePolicy>,
}

impl Opened {
    /// The relay's events as the light engine watches them.
    fn events(&mut self) -> crate::engine::live::PageEvents {
        self.policy.events(self.relay.events())
    }
}

impl std::ops::Deref for Opened {
    type Target = proxy::OpenRelay;
    fn deref(&self) -> &proxy::OpenRelay {
        &self.relay
    }
}

impl Fixture {
    async fn open(&self, session: &Session, doc: Document) -> Opened {
        self.open_judged(session, doc, &crate::judge::judges::base())
            .await
    }

    async fn open_judged(
        &self,
        session: &Session,
        doc: Document,
        judge: &crate::judge::Judge,
    ) -> Opened {
        self.open_with(session, doc, judge, crate::engine::equipped::store(), "c")
            .await
    }

    /// A relay for a render in `context`, asking and offering to `store`.
    async fn open_with(
        &self,
        session: &Session,
        doc: Document,
        judge: &crate::judge::Judge,
        store: Arc<ResourceStore>,
        context: &str,
    ) -> Opened {
        let policy = Arc::new(PagePolicy::relay(judge, doc.url.as_str(), store));
        let landed = crate::engine::live::DocumentResponse {
            status: doc.status.as_u16(),
            headers: doc.headers.clone(),
            url: doc.url.to_string(),
        };
        let relay = self
            .relay
            .open(
                Arc::new(session.clone()),
                context.to_string(),
                Some(STEP_EXIT),
                doc,
                landed,
                policy.clone(),
                self.traffic.clone(),
            )
            .await
            .unwrap();
        Opened { relay, policy }
    }

    /// A client using `relay` as its proxy and trusting only the test CA.
    fn client(&self, relay: &proxy::OpenRelay) -> reqwest::Client {
        reqwest::Client::builder()
            .proxy(reqwest::Proxy::all(relay.url()).unwrap())
            .tls_certs_only([reqwest::Certificate::from_pem(self.ca_cert.as_bytes()).unwrap()])
            .build()
            .unwrap()
    }
}

#[tokio::test]
async fn plain_http_request_is_relayed_with_the_sessions_headers() {
    let mut json = HeaderMap::new();
    json.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    json.insert(CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    json.insert(SET_COOKIE, HeaderValue::from_static("n=1"));
    let session = Session::default().reply(
        "http://a.test/api",
        Reply::Ok {
            status: 201,
            headers: json,
            chunks: vec!["{\"ok\":", "true}"],
        },
    );
    let f = fixture();
    let relay = f.open(&session, document(DOC, "doc")).await;

    let resp = f
        .client(&relay)
        .post("http://a.test/api")
        .header(USER_AGENT, "Renderer-a/1")
        .header(COOKIE, "sid=stale; js=1")
        .header(CONTENT_TYPE, "application/json")
        .header("origin", "https://a.test")
        .body("{\"q\":\"w\u{f6}rld\"}")
        .send()
        .await
        .unwrap();

    assert_eq!(resp.status(), 201);
    assert_eq!(resp.headers()[CONTENT_TYPE], "application/json");
    assert!(resp.headers().get(CONTENT_ENCODING).is_none());
    // Its cookies go to the page too, as a browser's replies set them.
    assert_eq!(resp.headers()[SET_COOKIE], "n=1");
    assert_eq!(resp.text().await.unwrap(), "{\"ok\":true}");

    let sent = session.sent();
    let [out] = sent.as_slice() else {
        panic!("{sent:?}")
    };
    assert_eq!(
        (out.method.clone(), out.url.as_str(), out.requester),
        (Method::POST, "http://a.test/api", Requester::Page)
    );
    assert_eq!(
        out.body.as_deref(),
        Some("{\"q\":\"w\u{f6}rld\"}".as_bytes())
    );
    // The client writes its own identity, transport and cookies.
    for gone in [USER_AGENT, COOKIE, HOST] {
        assert!(out.headers.get(&gone).is_none(), "{gone}");
    }
    assert!(out.headers.get("proxy-connection").is_none());
    assert_eq!(out.headers[CONTENT_TYPE], "application/json");
    assert_eq!(out.headers["origin"], "https://a.test");
    // The page's cookies go beside the session's (whose win is the client's).
    assert_eq!(
        out.cookies,
        vec![("sid".into(), "stale".into()), ("js".into(), "1".into())]
    );
}

/// An upload is read no further than the step's traffic left: one past it is answered `502` and
/// never sent; one within it is.
#[tokio::test]
async fn an_upload_past_the_steps_traffic_left_is_refused_unsent() {
    let session = Session::default().reply("http://a.test/api", text("ok"));
    let mut f = fixture();
    f.traffic = Traffic::new(10);
    f.traffic.cross(4);
    let relay = f.open(&session, document(DOC, "doc")).await;
    let post = |body: &'static str| f.client(&relay).post("http://a.test/api").body(body).send();

    assert_eq!(post("seven b").await.unwrap().status(), 502);
    assert!(session.sent().is_empty(), "{:?}", session.sent());
    assert_eq!(post("six b!").await.unwrap().status(), 200);
    assert_eq!(session.sent().len(), 1);
}

/// The relay takes a connection from the renderer's address alone: any other is closed with
/// nothing read or sent.
#[tokio::test]
async fn a_connection_not_from_the_renderer_is_closed_with_nothing_sent() {
    let session = Session::default().reply("http://a.test/api", text("ok"));
    let (ca_cert, ca_key) = test_ca();
    // The renderer is elsewhere: a connection from loopback is not its.
    let renderer = BrowserAddress::new("192.0.2.7".parse().unwrap());
    let f = Fixture {
        relay: Relay::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            &ca_cert,
            &ca_key,
            renderer.clone(),
        )
        .unwrap(),
        ca_cert,
        traffic: Traffic::default(),
    };
    let relay = f.open(&session, document(DOC, "doc")).await;
    let refused = f.client(&relay).get("http://a.test/api").send().await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(session.sent().is_empty(), "{:?}", session.sent());

    // Its connection made to this address since: taken.
    renderer.set(Ipv4Addr::LOCALHOST.into());
    let resp = f
        .client(&relay)
        .get("http://a.test/api")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(session.sent().len(), 1);
}

#[tokio::test]
async fn tunnelled_tls_request_is_relayed() {
    let session = Session::default().reply("https://cdn.b.test/app.js?v=2", text("run()"));
    let f = fixture();
    let relay = f.open(&session, document(DOC, "doc")).await;

    let resp = f
        .client(&relay)
        .get("https://cdn.b.test/app.js?v=2")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.text().await.unwrap(), "run()");

    let sent = session.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, "https://cdn.b.test/app.js?v=2");
    assert_eq!(sent[0].requester, Requester::Page);
}

#[tokio::test]
async fn the_document_is_served_from_memory_once() {
    let session = Session::default().reply(DOC, text("from the session"));
    let f = fixture();
    let relay = f
        .open(&session, document(DOC, "<html>fetched</html>"))
        .await;
    let client = f.client(&relay);

    let first = client.get(format!("{DOC}#top")).send().await.unwrap();
    assert_eq!(first.status(), 200);
    assert_eq!(first.headers()[CONTENT_TYPE], "text/html");
    assert_eq!(first.text().await.unwrap(), "<html>fetched</html>");
    assert!(session.sent().is_empty(), "the document never goes out");

    // The page asking for it again is the page's own request.
    let again = client.get(DOC).send().await.unwrap();
    assert_eq!(again.text().await.unwrap(), "from the session");
    assert_eq!(session.sent().len(), 1);
}

#[tokio::test]
async fn images_fonts_media_and_upgrades_are_refused_unsent() {
    let session = Session::default();
    let f = fixture();
    let relay = f.open(&session, document(DOC, "doc")).await;
    let client = f.client(&relay);

    let refused = [
        // What an <img> asks for.
        client.get("http://a.test/pic").header(
            ACCEPT,
            "image/avif,image/webp,image/apng,image/svg+xml,image/*,*/*;q=0.8",
        ),
        // Fetch metadata, sent to https addresses.
        client
            .get("https://a.test/f")
            .header("sec-fetch-dest", "font"),
        client
            .get("https://a.test/v")
            .header("sec-fetch-dest", "video"),
        // No metadata, no image Accept: the extension.
        client.get("http://a.test/clip.MP4"),
        client.get("http://a.test/f.woff2?v=1"),
        // A WebSocket cannot go through the session.
        client
            .get("http://a.test/socket")
            .header("connection", "upgrade")
            .header("upgrade", "websocket"),
    ];
    for req in refused {
        assert_eq!(req.send().await.unwrap().status(), 403);
    }
    assert!(session.sent().is_empty(), "{:?}", session.sent());
}

#[tokio::test]
async fn a_request_that_cannot_be_sent_is_a_bad_gateway() {
    let session = Session::default();
    let f = fixture();
    let relay = f.open(&session, document(DOC, "doc")).await;
    let resp = f
        .client(&relay)
        .get("https://a.test/broken.js")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 502);
    assert_eq!(session.sent().len(), 1);
}

/// Why a request failed is logged with its causes, as the session said them.
#[tokio::test]
async fn a_failed_request_is_logged_with_why() {
    const API: &str = "https://a.test/gateway/graphql";
    let session = Session::default().reply(
        API,
        Reply::Failed(
            NetError::Unknown,
            "error sending request: http2 error: stream error received: unexpected internal error encountered",
        ),
    );
    let f = fixture();
    let relay = f.open(&session, document(DOC, "doc")).await;
    let logs = nr_testing::logs::debugs();
    let resp = f.client(&relay).post(API).send().await.unwrap();
    assert_eq!(resp.status(), 502);
    assert!(
        logs.said(&[
            "page request",
            API,
            "did=sent",
            "status=502",
            "ended=failed",
            "Unknown: error sending request: http2 error: stream error received"
        ]),
        "{:?}",
        logs.lines()
    );
}

/// Each request the relay handles is logged once.
#[tokio::test]
async fn each_request_is_logged_once_with_what_was_done_and_no_exit() {
    const OWN: &str = "https://a.test/app.js";
    const TRACKER: &str = "https://tracker.example/t.js";
    const BROKEN: &str = "https://a.test/broken.js";
    const PICTURE: &str = "https://a.test/a.png";
    let judge = crate::judge::judges::layered(&[(
        "interception.yaml",
        "block:\n- id: t\n  rule: '||tracker.example^$script'\n  why: a tracker\n",
    )]);
    let session = Session::default().reply(OWN, text("var app;"));
    let f = fixture();
    let relay = f.open_judged(&session, document(DOC, "doc"), &judge).await;
    let client = f.client(&relay);
    let logs = nr_testing::logs::debugs();
    let script = |url: &'static str| client.get(url).header("sec-fetch-dest", "script").send();
    assert_eq!(client.get(DOC).send().await.unwrap().status(), 200);
    assert_eq!(script(OWN).await.unwrap().status(), 200);
    assert_eq!(script(TRACKER).await.unwrap().status(), 502);
    assert_eq!(script(BROKEN).await.unwrap().status(), 502);
    let picture = client.get(PICTURE).header("sec-fetch-dest", "image").send();
    assert_eq!(picture.await.unwrap().status(), 403);

    let lines: Vec<String> = logs
        .lines()
        .into_iter()
        .filter(|l| l.starts_with("page request "))
        .collect();
    assert_eq!(lines.len(), 5, "{lines:?}");
    for words in [
        &[
            DOC,
            "kind=Document",
            "did=the document fetched",
            "status=200",
            "bytes=3",
        ][..],
        &[
            OWN,
            "kind=Script",
            "did=sent",
            "status=200",
            "bytes=8",
            "ended=answered",
        ],
        &[
            TRACKER,
            "did=blocked",
            "status=502",
            "ended=refused by the relay",
        ],
        &[BROKEN, "did=sent", "status=502", "ended=failed", "error="],
        &[
            PICTURE,
            "kind=Image",
            "status=403",
            "ended=refused by the relay",
        ],
    ] {
        assert!(logs.said(words), "{words:?}: {lines:?}");
    }
    for line in &lines {
        assert!(!line.contains("secret"), "a credential: {line}");
        assert!(!line.contains("p.example"), "the exit's address: {line}");
    }
    assert!(logs.said(&[BROKEN, "[proxy]"]), "{lines:?}");
}

/// An address is logged cut at 120 characters, `…` marking the cut.
#[tokio::test]
async fn a_long_address_is_logged_cut() {
    let long = format!("https://a.test/{}", "x".repeat(200));
    let session = Session::default();
    let f = fixture();
    let relay = f.open(&session, document(DOC, "doc")).await;
    let logs = nr_testing::logs::debugs();
    let resp = f.client(&relay).get(&long).send().await.unwrap();
    assert_eq!(resp.status(), 502);
    let cut: String = long.chars().take(120).collect();
    assert!(logs.said(&[&format!("url={cut}… ")]), "{:?}", logs.lines());
    assert!(
        !logs.said(&["page request ", &long[..121]]),
        "{:?}",
        logs.lines()
    );
}

#[tokio::test]
async fn renders_at_once_each_reach_their_own_session() {
    let one = Session::default().reply("https://a.test/api", text("one"));
    let two = Session::default().reply("https://a.test/api", text("two"));
    let f = fixture();
    let (relay_one, relay_two) = tokio::join!(
        f.open(&one, document(DOC, "doc one")),
        f.open(&two, document(DOC, "doc two"))
    );
    assert_ne!(relay_one.url(), relay_two.url());
    let (c1, c2) = (f.client(&relay_one), f.client(&relay_two));

    let get = |client: &reqwest::Client, url: &str| {
        let req = client.get(url).send();
        async move { req.await.unwrap().text().await.unwrap() }
    };
    let (d1, d2, a1, a2) = tokio::join!(
        get(&c1, DOC),
        get(&c2, DOC),
        get(&c1, "https://a.test/api"),
        get(&c2, "https://a.test/api"),
    );
    assert_eq!((d1.as_str(), d2.as_str()), ("doc one", "doc two"));
    assert_eq!((a1.as_str(), a2.as_str()), ("one", "two"));
    assert_eq!((one.sent().len(), two.sent().len()), (1, 1));
}

#[test]
fn a_request_is_told_by_its_kind_as_a_proxy_sees_it() {
    let url = |s: &str| Url::parse(s).unwrap();
    let headers = |pairs: &[(&'static str, &'static str)]| {
        let mut h = HeaderMap::new();
        for (k, v) in pairs {
            h.insert(*k, HeaderValue::from_static(v));
        }
        h
    };
    let kind = |u: &str, h: &HeaderMap| kind_of(&url(u), h);
    // Fetch metadata decides when it is there: a script's fetch of an image address is the page's
    // data.
    assert_eq!(
        kind(
            "https://a.test/x.png",
            &headers(&[("sec-fetch-dest", "empty")])
        ),
        (RequestKind::Data, true)
    );
    assert_eq!(
        kind("https://a.test/x", &headers(&[("sec-fetch-dest", "image")])),
        (RequestKind::Image, true)
    );
    assert_eq!(
        kind(
            "https://a.test/f",
            &headers(&[("sec-fetch-dest", "iframe")])
        ),
        (RequestKind::Document, false)
    );
    assert_eq!(
        kind("https://a.test/ws", &headers(&[("upgrade", "websocket")])),
        (RequestKind::Socket, true)
    );
    // Navigations accept images too, but not first.
    assert_eq!(
        kind(
            "http://a.test/",
            &headers(&[(
                "accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8"
            )])
        ),
        (RequestKind::Document, true)
    );
    // A style sheet's request names `text/css` first, as a browser's does (and a renderer's,
    // measured 2026-12-08): one whose address names no extension is a style sheet too.
    let sheet = headers(&[("accept", "text/css,*/*;q=0.1")]);
    assert_eq!(
        kind("http://a.test/w/load.php?modules=site&only=styles", &sheet),
        (RequestKind::Style, true)
    );
    assert_eq!(
        kind("http://a.test/s", &headers(&[("accept", "Text/CSS")])),
        (RequestKind::Style, true)
    );
    // Fetch metadata decides over it: a script's fetch asking for a sheet's text is data.
    assert_eq!(
        kind(
            "https://a.test/s",
            &headers(&[("accept", "text/css"), ("sec-fetch-dest", "empty")])
        ),
        (RequestKind::Data, true)
    );
    // As the renderers ask a secure address (each light renderer measured, 2026-12-08): a
    // script's load is a script whatever its address names, a sheet's (one renderer's accepting
    // anything) a style sheet, a data request data.
    let sensor = "https://a.test/6Cjy-7/rn8JCt/DAuHiu/xIsgNAw-/A/cp9wmXaz3rYr/cFZrcFIKBg";
    let renderer = |dest: &'static str| {
        headers(&[
            ("accept", "*/*"),
            ("sec-fetch-site", "same-origin"),
            ("sec-fetch-mode", "no-cors"),
            ("sec-fetch-dest", dest),
        ])
    };
    assert_eq!(
        kind(sensor, &renderer("script")),
        (RequestKind::Script, true)
    );
    assert_eq!(
        kind("https://a.test/w/load.php", &renderer("style")),
        (RequestKind::Style, true)
    );
    assert_eq!(kind(sensor, &renderer("empty")), (RequestKind::Data, true));
    // To an `http` address they send no fetch metadata, and a script's load carries what a data
    // request does: one whose address names no extension is told data.
    assert_eq!(
        kind(
            "http://a.test/6Cjy-7/rn8JCt/DAuHiu/xIsgNAw-/A/cp9wmXaz3rYr/cFZrcFIKBg",
            &headers(&[("accept", "*/*")])
        ),
        (RequestKind::Data, true)
    );
    let none = HeaderMap::new();
    for (u, k) in [
        ("http://a.test/app.js", RequestKind::Script),
        ("http://a.test/s.css", RequestKind::Style),
        ("http://a.test/icons.svg", RequestKind::Image),
        ("http://a.test/", RequestKind::Data),
        ("http://a.test/a.JPG", RequestKind::Image),
        ("http://a.test/f.ttf", RequestKind::Font),
        ("http://a.test/s.vtt", RequestKind::Media),
    ] {
        assert_eq!(kind(u, &none), (k, true), "{u}");
    }
    // A prefetch is told by its headers, by the request policy (the judge's seed).
    let judge = crate::judge::judges::base();
    let policy = PagePolicy::relay(&judge, "https://a.test/", crate::engine::equipped::store());
    let told = |h: &HeaderMap| {
        let (named, main_frame) = kind("https://a.test/next", h);
        (policy.kind(named, h), main_frame)
    };
    assert_eq!(
        told(&headers(&[
            ("sec-fetch-dest", "empty"),
            ("sec-purpose", "prefetch")
        ])),
        (RequestKind::Prefetch, true)
    );
    assert_eq!(
        told(&headers(&[
            ("sec-fetch-dest", "document"),
            ("sec-purpose", "prefetch")
        ])),
        (RequestKind::Document, true)
    );
}

#[tokio::test]
async fn a_lists_next_part_is_held_unsent_until_the_render_ends() {
    const FIRST: &str = "https://a.test/svc/more/?after=t3_first0001";
    const NEXT: &str = "https://a.test/svc/more/?after=t3_second002";
    let session = Session::default().reply(
        FIRST,
        text("<a-part src=\"/svc/more/?after=t3_second002\"></a-part>"),
    );
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);
    let fetch = |url: &'static str| client.get(url).header("sec-fetch-dest", "empty").send();

    // The part the document names goes out and is kept.
    assert_eq!(fetch(FIRST).await.unwrap().status(), 200);
    // The part its reply names is held: not sent, told only as held, and answered only as the
    // render ends.
    let held = tokio::spawn(fetch(NEXT));
    let (mut told, mut held_told) = (Vec::new(), 0);
    let tell = |event, told: &mut Vec<String>, held_told: &mut u32| match event {
        crate::engine::live::PageEvent::RequestSent { url, .. } => told.push(url),
        crate::engine::live::PageEvent::RequestHeld { .. } => *held_told += 1,
        _ => {}
    };
    while held_told == 0 {
        let event = events.next().await.expect("told held");
        tell(event, &mut told, &mut held_told);
    }
    drop(relay);
    assert_eq!(held.await.unwrap().unwrap().status(), 502);
    let sent: Vec<_> = session.sent().into_iter().map(|r| r.url).collect();
    assert_eq!(sent, [FIRST]);
    // The client's connections closed, the relay's events end.
    drop(client);
    while let Some(event) = events.next().await {
        tell(event, &mut told, &mut held_told);
    }
    assert_eq!(
        (told.as_slice(), held_told),
        ([FIRST.to_string()].as_slice(), 1)
    );
}

/// A list's next part held is sent once an act of the request's own lets it go, and told let go.
#[tokio::test]
async fn a_held_next_part_is_sent_once_an_act_lets_it_go() {
    use crate::actions::Acts;
    const FIRST: &str = "https://a.test/svc/more/?after=t3_first0001";
    const NEXT: &str = "https://a.test/svc/more/?after=t3_second002";
    let session = Session::default()
        .reply(FIRST, text("{\"after\":\"t3_second002\"}"))
        .reply(NEXT, text("{}"));
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);
    let fetch = |url: &'static str| client.get(url).header("sec-fetch-dest", "empty").send();
    assert_eq!(fetch(FIRST).await.unwrap().status(), 200);
    let held = tokio::spawn(fetch(NEXT));
    while !matches!(
        events.next().await.expect("told held"),
        crate::engine::live::PageEvent::RequestHeld { .. }
    ) {}
    assert_eq!(session.sent().len(), 1);
    relay.policy.begin();
    assert_eq!(held.await.unwrap().unwrap().status(), 200);
    let sent: Vec<_> = session.sent().into_iter().map(|r| r.url).collect();
    assert_eq!(sent, [FIRST, NEXT]);
    while !matches!(
        events.next().await.expect("told let go"),
        crate::engine::live::PageEvent::RequestReleased { .. }
    ) {}
}

/// A list's next part asked for by the cursor its POST's body carries is held too.
#[tokio::test]
async fn a_next_part_a_body_asks_for_is_held_unsent() {
    const NEXT: &str = "https://a.test/youtubei/v1/next";
    let session = Session::default().reply(
        NEXT,
        text("{\"continuationCommand\":{\"token\":\"Eg0SC2Rmb3Jfc2Vjb25k\"}}"),
    );
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);
    let post = |cursor: &str| {
        client
            .post(NEXT)
            .header("sec-fetch-dest", "empty")
            .header(CONTENT_TYPE, "application/json")
            .body(format!("{{\"continuation\":\"{cursor}\"}}"))
            .send()
    };
    // The part the document names goes out and is kept.
    assert_eq!(post("Eg0SC2Rmb3JfZmlyc3Q").await.unwrap().status(), 200);
    // The part its reply names is held: not sent, told as held.
    let held = tokio::spawn(post("Eg0SC2Rmb3Jfc2Vjb25k"));
    while !matches!(
        events.next().await.expect("told held"),
        crate::engine::live::PageEvent::RequestHeld { .. }
    ) {}
    assert_eq!(session.sent().len(), 1);
    drop(relay);
    assert_eq!(held.await.unwrap().unwrap().status(), 502);
}

/// A cut fails what is on its way; once the read it was for is answered, what the page asks goes
/// out.
#[tokio::test]
async fn a_cut_fails_what_is_on_its_way_and_lets_what_is_asked_after_the_read_go() {
    const SLOW: &str = "https://a.test/slow";
    const LATER: &str = "https://a.test/later";
    let session = Session::default()
        .reply(SLOW, Reply::Never)
        .reply(LATER, text("came"));
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);

    let slow = tokio::spawn(client.get(SLOW).send());
    // On its way once the engine is told it was sent.
    assert!(matches!(
        events.next().await,
        Some(crate::engine::live::PageEvent::RequestSent { .. })
    ));
    let reading = relay.cut();
    assert_eq!(slow.await.unwrap().unwrap().status(), 502);
    assert!(matches!(
        events.next().await,
        Some(crate::engine::live::PageEvent::RequestEnded { ended, .. }) if ended.status.is_none()
    ));
    drop(reading);
    let later = client.get(LATER).send().await.unwrap();
    assert_eq!(later.text().await.unwrap(), "came");
}

/// What the page asks while it is read is held before anything is done with it, neither sent nor
/// answered (an image it is never given too), and told held. Once the read is answered, what it
/// asks goes out again; a page closed after its read lets what it asked meanwhile go nowhere.
#[tokio::test]
async fn what_the_page_asks_while_it_is_read_is_held_and_goes_nowhere_with_the_page_closed() {
    use crate::engine::live::PageEvent;
    const ASKED: &str = "https://a.test/asked";
    const IMAGE: &str = "https://a.test/i.png";
    const LATER: &str = "https://a.test/later";
    let session = Session::default()
        .reply(ASKED, text("asked"))
        .reply(LATER, text("later"));
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);

    let reading = relay.cut();
    let asked = tokio::spawn(client.get(ASKED).header("sec-fetch-dest", "empty").send());
    let image = tokio::spawn(client.get(IMAGE).send());
    for _ in 0..2 {
        assert!(matches!(
            events.next().await,
            Some(PageEvent::RequestHeld { .. })
        ));
    }
    // The read answered: what the page asks now goes out; what it asked meanwhile is still held.
    drop(reading);
    let later = client.get(LATER).send().await.unwrap();
    assert_eq!(later.text().await.unwrap(), "later");
    assert!(!asked.is_finished() && !image.is_finished());
    // The page closed after its read: none of what it asked while it was read was answered.
    drop(relay);
    assert_eq!(asked.await.unwrap().unwrap().status(), 502);
    assert_eq!(image.await.unwrap().unwrap().status(), 502, "not refused: held");
    let sent: Vec<_> = session.sent().into_iter().map(|r| r.url).collect();
    assert_eq!(sent, [LATER]);
}

/// What the page asked while it was read goes once the page goes on after the read (it is acted on,
/// or watched again), told let go, then sent as a request asked then.
#[tokio::test]
async fn what_the_page_asked_while_it_was_read_goes_once_it_goes_on() {
    use crate::engine::live::PageEvent;
    const ASKED: &str = "https://a.test/asked";
    let session = Session::default().reply(ASKED, text("asked"));
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);

    let reading = relay.cut();
    let asked = tokio::spawn(client.get(ASKED).header("sec-fetch-dest", "empty").send());
    let Some(PageEvent::RequestHeld { id }) = events.next().await else {
        panic!("told held")
    };
    drop(reading);
    assert!(session.sent().is_empty(), "held past its read, until the page goes on");
    relay.go_on();
    let resp = asked.await.unwrap().unwrap();
    assert_eq!(resp.text().await.unwrap(), "asked");
    let sent: Vec<_> = session.sent().into_iter().map(|r| r.url).collect();
    assert_eq!(sent, [ASKED]);
    assert!(matches!(
        events.next().await,
        Some(PageEvent::RequestReleased { id: released }) if released == id
    ));
    assert!(matches!(
        events.next().await,
        Some(PageEvent::RequestSent { id: told, url, .. }) if told == id && url == ASKED
    ));
}

/// A request the renderer gave up while it was on its way is told ended, failed.
#[tokio::test]
async fn a_request_the_renderer_gave_up_is_told_ended_and_held_no_more() {
    use crate::engine::live::PageEvent;
    use crate::judge::Runs;
    const SLOW: &str = "http://a.test/app.js";
    let session = Session::default().reply(SLOW, Reply::Never);
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let mut activity = crate::judge::judges::base().activity(Runs::Renderer);

    let given_up = tokio::spawn(f.client(&relay).get(SLOW).send());
    let Some(PageEvent::RequestSent {
        id,
        url,
        kind,
        document,
        listing,
        ..
    }) = events.next().await
    else {
        panic!("told sent first")
    };
    let sent = crate::judge::Sent {
        url: &url,
        kind,
        document: document.as_deref(),
        listing,
    };
    activity.sent(id.clone(), sent, Instant::now());
    let open = activity.counted(Instant::now());
    assert_eq!(open.requests_open, 1, "a script on its way holds the page");

    given_up.abort();
    let Some(PageEvent::RequestEnded {
        id: ended_id,
        ended,
    }) = events.next().await
    else {
        panic!("told ended")
    };
    assert_eq!(ended_id, id);
    assert_eq!((ended.status, ended.reset), (None, false), "failed");
    activity.ended(&id, ended, Instant::now());
    assert_eq!(activity.counted(Instant::now()).requests_open, 0);
}

/// A data request the page asks of its own site, as the relay reads its reply from the site: a
/// stream (bloomberg's market stream; 2026-12-08: logic fix; the owner picked recognition by the
/// request header, and is asked) holds the page until its first bytes came, then is a live
/// channel, none of its activity, though the renderer gets nothing of it;
/// one that sends nothing holds it as a data request that never answers; a reply of JSON to an
/// Accept that names event-stream is waited for until it ends.
#[tokio::test]
async fn a_stream_holds_the_page_until_the_relay_reads_its_first_bytes() {
    use crate::engine::live::PageEvent;
    use crate::judge::Runs;
    const STREAM: &str = "https://a.test/live/stream";
    const SILENT: &str = "https://a.test/live/quiet";
    const QUOTE: &str = "https://a.test/api/quote";
    let mut json = HeaderMap::new();
    json.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    let session = Session::default()
        .reply(STREAM, Reply::Stream(vec!["data: {\"px\":1}\n\n"]))
        .reply(SILENT, Reply::Stream(vec![]))
        .reply(
            QUOTE,
            Reply::Ok {
                status: 200,
                headers: json,
                chunks: vec!["{\"px\":", "1}"],
            },
        );
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);
    let mut activity = crate::judge::judges::base().activity(Runs::Renderer);
    let ask = |url: &'static str| {
        client
            .get(url)
            .header("sec-fetch-dest", "empty")
            .header(ACCEPT, "application/json, text/event-stream")
            .send()
    };
    // Each request's events, fed to the page's activity; what each was open as, counted, before the
    // next event is read.
    let mut next = async |activity: &mut crate::judge::Activity| {
        let event = events.next().await.expect("an event");
        let now = Instant::now();
        let work = match &event {
            PageEvent::RequestSent {
                id,
                url,
                kind,
                document,
                listing,
                ..
            } => {
                let sent = crate::judge::Sent {
                    url,
                    kind: *kind,
                    document: document.as_deref(),
                    listing: *listing,
                };
                activity.sent(id.clone(), sent, now);
                false
            }
            PageEvent::ReplyBegan {
                id,
                status,
                headers,
            } => activity.began(id, *status, headers, now),
            PageEvent::RequestEnded { id, ended } => activity.ended(id, ended.clone(), now),
            other => panic!("{other:?}"),
        };
        let counted = activity.counted(now);
        (event, work, (counted.requests_open, counted.own_data_open))
    };

    // The stream: held once sent, freed by its first bytes, the page's work; its end nothing.
    let stream = tokio::spawn(ask(STREAM));
    let (sent, _, open) = next(&mut activity).await;
    assert!(matches!(
        sent,
        PageEvent::RequestSent {
            kind: RequestKind::Data,
            ..
        }
    ));
    assert_eq!(open, (1, 1), "sent, its first bytes not come");
    let (began, work, open) = next(&mut activity).await;
    assert!(
        matches!(
            began,
            PageEvent::ReplyBegan {
                status: Some(200),
                ..
            }
        ),
        "{began:?}"
    );
    assert!(work, "its first bytes are the page's work");
    assert_eq!(open, (0, 0), "a live channel");
    stream.abort();
    let (ended, work, open) = next(&mut activity).await;
    assert!(matches!(ended, PageEvent::RequestEnded { .. }), "{ended:?}");
    assert_eq!((work, open), (false, (0, 0)), "its end ends nothing");

    // A stream that sends nothing: held until it ends, as any data request.
    let silent = tokio::spawn(ask(SILENT));
    let (_, _, open) = next(&mut activity).await;
    assert_eq!(open, (1, 1));
    silent.abort();
    let (ended, work, open) = next(&mut activity).await;
    assert!(
        matches!(ended, PageEvent::RequestEnded { .. }),
        "{ended:?}: no first bytes"
    );
    assert_eq!((work, open), (true, (0, 0)));

    // JSON asked with an Accept that names event-stream: its first bytes free nothing, its end does.
    let quote = ask(QUOTE).await.unwrap();
    assert_eq!(quote.text().await.unwrap(), "{\"px\":1}");
    let (_, _, open) = next(&mut activity).await;
    assert_eq!(open, (1, 1));
    let (began, work, open) = next(&mut activity).await;
    assert!(matches!(began, PageEvent::ReplyBegan { .. }), "{began:?}");
    assert_eq!((work, open), (false, (1, 1)), "no stream: waited for");
    let (ended, work, open) = next(&mut activity).await;
    assert!(matches!(ended, PageEvent::RequestEnded { .. }), "{ended:?}");
    assert_eq!((work, open), (true, (0, 0)));
}

/// A page's own data request the site reset reaches the facts of its own requests as a reset.
#[tokio::test]
async fn an_own_data_request_the_site_reset_is_refused_and_one_the_exit_failed_is_not() {
    use crate::engine::live::PageEvent;
    use crate::judge::Runs;
    const RESET: &str = "https://a.test/gateway/graphql";
    const EXIT: &str = "https://a.test/api/cart";
    const UNKNOWN: &str = "https://a.test/api/other";
    let session = Session::default()
        .reply(
            RESET,
            Reply::Failed(NetError::Reset, "http2 error: stream error received"),
        )
        .reply(EXIT, Reply::Failed(NetError::ProxyConnect, "tunnel error"))
        .reply(UNKNOWN, Reply::Failed(NetError::Unknown, "something odd"));
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let mut activity = crate::judge::judges::base().activity(Runs::Renderer);
    let client = f.client(&relay);
    for url in [RESET, EXIT, UNKNOWN] {
        let resp = client
            .post(url)
            .header("sec-fetch-dest", "empty")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 502);
    }
    while let Some(Some(event)) = events.next().now_or_never() {
        match event {
            PageEvent::RequestSent {
                id,
                url,
                kind,
                document,
                listing,
                ..
            } => {
                let sent = crate::judge::Sent {
                    url: &url,
                    kind,
                    document: document.as_deref(),
                    listing,
                };
                activity.sent(id, sent, Instant::now());
            }
            PageEvent::RequestEnded { id, ended } => {
                activity.ended(&id, ended, Instant::now());
            }
            _ => {}
        }
    }
    assert_eq!(activity.counted(Instant::now()).own_data_refused, 1);
    let own: Vec<_> = activity
        .own_requests()
        .iter()
        .map(|r| r.asked_url().to_string())
        .collect();
    assert_eq!(own, [RESET]);
}

#[tokio::test]
async fn an_anti_bot_vendors_request_and_script_are_kept_out() {
    const BY_HOST: &str = "https://guard.example/tag.js";
    const BY_TEXT: &str = "https://a.test/include/tags.js";
    const OWN: &str = "https://a.test/app.js";
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: guard\n  hosts: ['guard.example']\n  scripts: ['\\bGuardTag\\b']\n",
    )]);
    let session = Session::default()
        .reply(BY_HOST, text("var GuardTag;"))
        .reply(BY_TEXT, text("var GuardTag = {};"))
        .reply(OWN, text("var app;"));
    let f = fixture();
    let relay = f.open_judged(&session, document(DOC, "doc"), &judge).await;
    let client = f.client(&relay);
    let script = |url: &'static str| client.get(url).header("sec-fetch-dest", "script").send();

    // By its address: not sent.
    assert_eq!(script(BY_HOST).await.unwrap().status(), 403);
    assert_eq!(script(BY_TEXT).await.unwrap().status(), 403);
    let own = script(OWN).await.unwrap();
    assert_eq!(own.text().await.unwrap(), "var app;");
    let sent: Vec<_> = session.sent().into_iter().map(|r| r.url).collect();
    assert_eq!(sent, [BY_TEXT, OWN]);
    let counts = relay.policy.requests();
    assert_eq!((counts.vendor_requests, counts.vendor_scripts), (1, 1));
}

/// A vendor's script a site serves from a scrambled path of its own (Akamai's sensor) is sent, as a
/// browser sends it, and kept out of the renderer by its first bytes (2026-12-08: logic fix, one
/// recognition, by the text); the page's own data request to a path of that shape is sent.
#[tokio::test]
async fn a_vendors_script_from_a_scrambled_path_is_kept_out_by_its_text_and_data_there_is_sent() {
    const SENSOR: &str =
        "https://a.test/6Cjy-7/rn8JCt/DAuHiu/xIsgNAw-/A/cp9wmXaz3rYr/cFZrcFIKBg?v=ed4d05ba";
    const REVIEWS: &str = "https://a.test/api/v2/shops/12/items/34/reviews/56";
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: guard\n  scripts: ['\\bbmak\\b']\n",
    )]);
    let session = Session::default()
        .reply(SENSOR, text("var bmak;"))
        .reply(REVIEWS, text("{}"));
    let f = fixture();
    let relay = f.open_judged(&session, document(DOC, "doc"), &judge).await;
    let client = f.client(&relay);
    let asked = |url: &'static str, mode: &'static str, dest: &'static str| {
        client
            .get(url)
            .header(ACCEPT, "*/*")
            .header("sec-fetch-site", "same-origin")
            .header("sec-fetch-mode", mode)
            .header("sec-fetch-dest", dest)
            .send()
    };

    assert_eq!(
        asked(SENSOR, "no-cors", "script").await.unwrap().status(),
        403
    );
    assert_eq!(asked(REVIEWS, "cors", "empty").await.unwrap().status(), 200);
    let sent: Vec<_> = session.sent().into_iter().map(|r| r.url).collect();
    assert_eq!(sent, [SENSOR, REVIEWS]);
    let counts = relay.policy.requests();
    assert_eq!((counts.vendor_requests, counts.vendor_scripts), (0, 1));
}

/// A script whose first bytes carry an anti-bot vendor's mark is kept out as soon as they came,
/// though the rest of it never comes; a mark cut between two chunks is found too.
#[tokio::test]
async fn a_vendors_script_is_kept_out_once_its_first_bytes_say_so() {
    use crate::engine::live::PageEvent;
    const TAG: &str = "https://a.test/include/tags.js";
    let judge = crate::judge::judges::layered(&[(
        "vendors.yaml",
        "- id: guard\n  scripts: ['\\bGuardTag\\b']\n",
    )]);
    let session = Session::default().reply(TAG, Reply::Opening(vec!["var Gua", "rdTag = {};"]));
    let f = fixture();
    let mut relay = f.open_judged(&session, document(DOC, "doc"), &judge).await;
    let mut events = relay.events();
    let client = f.client(&relay);

    let kept_out = client.get(TAG).header("sec-fetch-dest", "script").send();
    assert_eq!(kept_out.await.unwrap().status(), 403);
    assert_eq!(relay.policy.requests().vendor_scripts, 1);
    // The page is told it ended with the site's answer, as far as it was read.
    let ended = loop {
        match events.next().await {
            Some(PageEvent::RequestEnded { ended, .. }) => break ended,
            Some(_) => {}
            None => panic!("told ended"),
        }
    };
    assert_eq!(ended.status, Some(200));
    assert_eq!(ended.body.as_deref(), Some(&b"var GuardTag = {};"[..]));
}

#[tokio::test]
async fn a_blocked_request_is_failed_unsent_and_untold() {
    const TRACKER: &str = "https://tracker.example/t.js";
    const OWN: &str = "https://a.test/app.js";
    const SENDS: &str = "https://tracker.example/collect";
    let judge = crate::judge::judges::layered(&[(
        "interception.yaml",
        "block:\n- id: t\n  rule: '||tracker.example^$script'\n  why: a tracker\n",
    )]);
    let session = Session::default()
        .reply(TRACKER, text("var t;"))
        .reply(OWN, text("var app;"))
        .reply(SENDS, text("{}"));
    let f = fixture();
    let mut relay = f.open_judged(&session, document(DOC, "doc"), &judge).await;
    let mut events = relay.events();
    let client = f.client(&relay);
    let script = |url: &'static str| client.get(url).header("sec-fetch-dest", "script").send();

    assert_eq!(script(TRACKER).await.unwrap().status(), 502);
    assert_eq!(script(OWN).await.unwrap().text().await.unwrap(), "var app;");
    // A data request the rule does not name goes out.
    let data = client.get(SENDS).header("sec-fetch-dest", "empty").send();
    assert_eq!(data.await.unwrap().status(), 200);
    let sent: Vec<_> = session.sent().into_iter().map(|r| r.url).collect();
    assert_eq!(sent, [OWN, SENDS]);
    // The page is told of what was sent only.
    let mut told = Vec::new();
    while let Some(Some(event)) = events.next().now_or_never() {
        if let crate::engine::live::PageEvent::RequestSent { url, .. } = event {
            told.push(url);
        }
    }
    assert_eq!(told, [OWN, SENDS]);
    let counts = relay.policy.requests();
    assert_eq!((counts.sent, counts.blocked), (2, 1));
}

#[tokio::test]
async fn a_data_request_a_media_item_names_is_answered_as_media_unsent() {
    const SEGMENT: &str = "https://r1.video.example/videoplayback?n=1";
    const COMMENTS: &str = "https://a.test/api/comments";
    let judge = crate::judge::judges::layered(&[(
        "interception.yaml",
        "block:\n- id: s\n  media: '||video.example/videoplayback$xhr,media'\n  why: segments\n  leaves: '#player'\n",
    )]);
    let session = Session::default()
        .reply(SEGMENT, text("bytes"))
        .reply(COMMENTS, text("{}"));
    let f = fixture();
    let relay = f.open_judged(&session, document(DOC, "doc"), &judge).await;
    let client = f.client(&relay);
    let data = |url: &'static str| client.get(url).header("sec-fetch-dest", "empty").send();
    // As media is: refused, not sent.
    assert_eq!(data(SEGMENT).await.unwrap().status(), 403);
    assert_eq!(data(COMMENTS).await.unwrap().status(), 200);
    let sent: Vec<_> = session.sent().into_iter().map(|r| r.url).collect();
    assert_eq!(sent, [COMMENTS]);
    assert_eq!(relay.policy.requests().blocked, 1, "counted blocked");
}

/// A script any visitor may be given for ten minutes.
fn shared_script(body: &'static str) -> Reply {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/javascript"));
    headers.insert(
        CACHE_CONTROL,
        HeaderValue::from_static("public, max-age=600"),
    );
    Reply::Ok {
        status: 200,
        headers,
        chunks: vec![body],
    }
}

/// What the relay told of its page's requests so far; then what the policy keeps as they ended
/// runs.
async fn told(events: &mut crate::engine::live::PageEvents) -> Vec<String> {
    use crate::engine::live::PageEvent;
    let mut told = Vec::new();
    while let Some(Some(event)) = events.next().now_or_never() {
        match event {
            PageEvent::RequestSent { url, .. } => told.push(format!("sent {url}")),
            PageEvent::RequestEnded { ended, .. } => {
                told.push(format!("ended {}", ended.status.unwrap_or_default()));
            }
            _ => {}
        }
    }
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    told
}

#[tokio::test]
async fn a_script_two_renders_brought_is_given_to_a_third_from_the_store() {
    const APP: &str = "https://cdn.b.test/app.js";
    let heads = Arc::new(MemoryResourceHeadStore::default());
    let store = Arc::new(ResourceStore::new(
        heads.clone(),
        Arc::new(MemoryBodies::default()),
        64 << 20,
        Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    ));
    let judge = crate::judge::judges::base();
    let session = Session::default().reply(APP, shared_script("run()"));
    let f = fixture();
    for context in ["a", "b"] {
        let mut relay = f
            .open_with(
                &session,
                document(DOC, "doc"),
                &judge,
                store.clone(),
                context,
            )
            .await;
        let mut events = relay.events();
        let resp = f
            .client(&relay)
            .get(APP)
            .header("sec-fetch-dest", "script")
            .send()
            .await
            .unwrap();
        assert_eq!(resp.text().await.unwrap(), "run()");
        assert_eq!(
            told(&mut events).await,
            [format!("sent {APP}"), "ended 200".into()]
        );
        // What it brought is handed to the store.
        assert_eq!(relay.policy.requests().offered, 1);
    }
    assert_eq!(session.sent().len(), 2);
    let head = heads.head(&entry_key(None, APP)).await.unwrap().unwrap();
    assert_eq!(head.brought_by, ["a", "b"]);

    let mut relay = f
        .open_with(&session, document(DOC, "doc"), &judge, store, "c")
        .await;
    let mut events = relay.events();
    let resp = f
        .client(&relay)
        .get(APP)
        .header("sec-fetch-dest", "script")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert_eq!(resp.headers()[CONTENT_TYPE], "text/javascript");
    assert_eq!(resp.text().await.unwrap(), "run()");
    assert_eq!(session.sent().len(), 2, "nothing sent");
    // Told as sent and ended, as a browser tells one it was given.
    assert_eq!(
        told(&mut events).await,
        [format!("sent {APP}"), "ended 200".into()]
    );
    let counts = relay.policy.requests();
    assert_eq!((counts.sent, counts.from_store, counts.offered), (0, 1, 0));
}

/// A renderer asks for a style sheet once more for every link to it (every shadow root that links
/// it, say): what its document's load of it brought is given again, nothing sent.
#[tokio::test]
async fn a_sheet_the_document_loaded_is_given_again_and_not_sent() {
    const SHEET: &str = "https://a.test/shadow.css";
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/css"));
    headers.insert(SET_COOKIE, HeaderValue::from_static("exp=1; Path=/"));
    let session = Session::default().reply(
        SHEET,
        Reply::Ok {
            status: 200,
            headers,
            chunks: vec!["p{", "color:red}"],
        },
    );
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);
    let ask = || client.get(SHEET).header("sec-fetch-dest", "style").send();
    let first = ask().await.unwrap();
    assert!(first.headers().contains_key(SET_COOKIE));
    assert_eq!(first.text().await.unwrap(), "p{color:red}");
    assert_eq!(
        told(&mut events).await,
        [format!("sent {SHEET}"), "ended 200".into()]
    );

    let again = ask().await.unwrap();
    assert_eq!(again.status(), 200);
    assert_eq!(again.headers()[CONTENT_TYPE], "text/css");
    // Its cookies were set by the load that brought it, as a browser's memory cache gives it.
    assert!(!again.headers().contains_key(SET_COOKIE));
    assert_eq!(again.text().await.unwrap(), "p{color:red}");
    assert_eq!(session.sent().len(), 1, "nothing sent");
    // Told as sent and ended at once, as one the store gives.
    assert_eq!(
        told(&mut events).await,
        [format!("sent {SHEET}"), "ended 200".into()]
    );
    let counts = relay.policy.requests();
    assert_eq!(
        (
            counts.sent,
            counts.from_store,
            counts.from_memory,
            counts.from_memory_bytes
        ),
        (1, 0, 1, 12)
    );
}

/// Whether the site answered a document of the main frame's on its way.
#[tokio::test]
async fn a_document_the_relay_answered_itself_is_none_the_site_answered() {
    const ANSWERED: &str = "https://a.test/answered";
    const BROKEN: &str = "https://a.test/broken";
    const SLOW: &str = "https://a.test/slow";
    let session = Session::default()
        .reply(
            ANSWERED,
            Reply::Ok {
                status: 405,
                headers: HeaderMap::new(),
                chunks: vec![],
            },
        )
        .reply(SLOW, Reply::Never);
    let f = fixture();
    let mut relay = f.open(&session, document(DOC, "doc")).await;
    let mut events = relay.events();
    let client = f.client(&relay);
    let navigate = |url: &'static str| client.get(url).header("sec-fetch-dest", "document");

    let resp = navigate(ANSWERED).send().await.unwrap();
    assert_eq!(resp.status(), 405);
    assert!(relay.site_answered(&format!("{ANSWERED}#part")));
    assert!(!relay.site_answered(BROKEN), "not on its way");

    // Not sent: the relay's own 502.
    let resp = navigate(BROKEN).send().await.unwrap();
    assert_eq!(resp.status(), 502);
    assert!(!relay.site_answered(BROKEN));

    // Cut on its way: the relay's own 502.
    let slow = tokio::spawn(navigate(SLOW).send());
    while !matches!(
        events.next().await,
        Some(crate::engine::live::PageEvent::RequestSent { url, .. }) if url == SLOW
    ) {}
    drop(relay.cut());
    assert_eq!(slow.await.unwrap().unwrap().status(), 502);
    assert!(!relay.site_answered(SLOW));
}
