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
use crate::interfaces::{NetError, ScrapeError};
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
}

fn fixture() -> Fixture {
    let (ca_cert, ca_key) = test_ca();
    Fixture {
        relay: Relay::new(IpAddr::V4(Ipv4Addr::LOCALHOST), &ca_cert, &ca_key).unwrap(),
        ca_cert,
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
        self.open_with(session, doc, judge, None, "c").await
    }

    /// A relay for a render in `context`, asking and offering to `store`.
    async fn open_with(
        &self,
        session: &Session,
        doc: Document,
        judge: &crate::judge::Judge,
        store: Option<Arc<ResourceStore>>,
        context: &str,
    ) -> Opened {
        let policy = Arc::new(PagePolicy::relay(
            judge,
            doc.url.as_str(),
            &[],
            false,
            store,
        ));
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
    assert!(resp.headers().get(SET_COOKIE).is_none());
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
    let policy = PagePolicy::relay(&judge, "https://a.test/", &[], false, None);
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

#[tokio::test]
async fn a_cut_fails_what_is_on_its_way_and_lets_later_requests_go() {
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
    relay.cut();
    assert_eq!(slow.await.unwrap().unwrap().status(), 502);
    assert!(matches!(
        events.next().await,
        Some(crate::engine::live::PageEvent::RequestEnded { ended, .. }) if ended.status.is_none()
    ));
    let later = client.get(LATER).send().await.unwrap();
    assert_eq!(later.text().await.unwrap(), "came");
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
        named,
        ..
    }) = events.next().await
    else {
        panic!("told sent first")
    };
    let sent = crate::judge::Sent {
        url: &url,
        kind,
        document: document.as_deref(),
        named,
    };
    activity.sent(id.clone(), sent, Instant::now());
    let open = activity.counted(Instant::now());
    assert_eq!(
        (open.requests_open, open.own_scripts_open),
        (1, 1),
        "an own script on its way holds the page"
    );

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
    let open = activity.counted(Instant::now());
    assert_eq!((open.requests_open, open.own_scripts_open), (0, 0));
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
                named,
                ..
            } => {
                let sent = crate::judge::Sent {
                    url: &url,
                    kind,
                    document: document.as_deref(),
                    named,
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
                Some(store.clone()),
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
        .open_with(&session, document(DOC, "doc"), &judge, Some(store), "c")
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
    relay.cut();
    assert_eq!(slow.await.unwrap().unwrap().status(), 502);
    assert!(!relay.site_answered(SLOW));
}
