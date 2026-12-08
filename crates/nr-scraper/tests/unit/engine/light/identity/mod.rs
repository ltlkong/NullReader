//! Who a light step presents itself as, and the headers it sends.

use crate::interfaces::EngineNotes;
use crate::interfaces::Traffic;
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use async_trait::async_trait;
use futures::StreamExt;
use http::{HeaderMap, HeaderValue};
use nr_shared::error::chain;
use nr_shared::model::{FailureReason, RouteState};

use super::headers::compose;
use super::*;
use crate::interfaces::bundle::{AskedByOrigin, BrowserIdentity, Hint, SessionBundle};
use crate::interfaces::bundle::{SessionCapture, SessionState};
use crate::interfaces::tool::{ClientHeaders, HttpRequest, HttpResponse, Requester};

const URL: &str = "https://a.com/x";
const HINTED: &str =
    include_str!("../../../../fixtures/identity/chrome-158-linux/hinted-navigation.json");

/// A client that reproduces only the transports it is told, and records the browsers its sessions
/// are opened as and what they send.
#[derive(Default)]
struct Client {
    /// Ciphers summaries (`Tls::ja4_r`) it reproduces.
    transports: Vec<String>,
    /// The version of each browser a session was opened as.
    opened: Mutex<Vec<String>>,
    sent: Arc<Mutex<Vec<HttpRequest>>>,
    /// Response headers of every send.
    answer: HeaderMap,
}

struct Recorder {
    sent: Arc<Mutex<Vec<HttpRequest>>>,
    answer: HeaderMap,
}

#[async_trait]
impl HttpSession for Recorder {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        let final_url = req.url.clone();
        self.sent.lock().unwrap().push(req);
        Ok(HttpResponse {
            status: 200,
            headers: self.answer.clone(),
            final_url,
            headers_at: Instant::now(),
            body: futures::stream::empty().boxed(),
        })
    }

    fn state(&self) -> Result<SessionState, ScrapeError> {
        Ok(SessionState::default())
    }

    fn cookies_for(&self, _: &str) -> Result<Vec<(String, String)>, ScrapeError> {
        Ok(Vec::new())
    }
}

impl HttpClient for Client {
    fn presents(&self, identity: &BrowserIdentity) -> bool {
        self.transports.contains(&identity.transport.tls.ja4_r)
    }

    fn connections(&self) -> Result<Arc<dyn Connections>, ScrapeError> {
        unreachable!("these tests open each session on the client itself, as its connections")
    }
}

impl Connections for Client {
    fn session(
        &self,
        _: &FetchContext,
        identity: &BrowserIdentity,
    ) -> Result<Arc<dyn HttpSession>, ScrapeError> {
        self.opened.lock().unwrap().push(identity.version.clone());
        Ok(Arc::new(Recorder {
            sent: self.sent.clone(),
            answer: self.answer.clone(),
        }))
    }

    fn bytes(&self) -> u64 {
        0
    }

    /// None is ever open.
    fn closed(&self) -> futures::future::BoxFuture<'static, ()> {
        Box::pin(std::future::ready(()))
    }
}

fn client() -> Client {
    Client {
        transports: vec![built_in().transport.tls.ja4_r.clone()],
        ..Client::default()
    }
}

/// Another browser: the built-in one with a transport of its own.
fn other_browser(ja4_r: &str) -> BrowserIdentity {
    let mut identity = (*built_in()).clone();
    identity.version = "999.0.0.1".into();
    identity.transport.tls.ja4_r = ja4_r.into();
    identity
}

/// A session the browser `identity` captured, with what each origin asked.
fn captured_by(identity: BrowserIdentity, asked_hints: AskedByOrigin) -> SessionCapture {
    SessionCapture {
        identity,
        asked_hints,
        state: SessionState::default(),
    }
}

fn ctx(session: Option<SessionCapture>) -> FetchContext {
    let job = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole",
        "url": "https://a.com/x", "site": {"origin": "https://a.com", "template": null},
        "proxy": null,
        "route": {"state": "new"}, "capture_session": false, "actions": [], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    FetchContext {
        job,
        session: session.map(|capture| Arc::new(SessionBundle::new("https://a.com", 0, capture))),
        claimed_at_ms: 0,
        clock: nr_shared::time::Clock::simulated(0),
        files: Vec::new(),
        deadline: tokio::time::Instant::now() + Duration::from_secs(5),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

fn opened_as(client: &Client) -> Vec<String> {
    client.opened.lock().unwrap().clone()
}

#[test]
fn without_a_session_the_built_in_linux_chrome() {
    let client = client();
    let ctx = ctx(None);
    let opened = open(&ctx, &client, &client).unwrap();
    assert_eq!(opened_as(&client), vec!["158.0.8127.88"]);
    assert_eq!(built_in().platform, "Linux");
    assert_eq!(ctx.notes.noted().state, RouteState::New);
    drop(opened);
}

#[test]
fn the_browser_that_earned_the_session_when_it_is_reproduced() {
    let mut client = client();
    client.transports.push("t13-other".into());
    let captured = other_browser("t13-other");
    let ctx = ctx(Some(captured_by(captured, AskedByOrigin::new())));
    let opened = open(&ctx, &client, &client).unwrap();
    assert_eq!(opened_as(&client), vec!["999.0.0.1"]);
    assert_eq!(
        ctx.notes.noted().state,
        RouteState::Session,
        "the session is held"
    );
    drop(opened);
}

#[test]
fn a_browser_not_reproduced_leaves_the_session_to_heavy() {
    let client = client();
    let session = captured_by(other_browser("t13-unknown"), AskedByOrigin::new());
    match open(&ctx(Some(session)), &client, &client) {
        Err(ScrapeError::Failed(f)) => {
            // Not the session's fault, and not a refusal: the next route serves the task with it.
            assert_eq!(f.reason, FailureReason::RenderFailed);
            assert!(f.message.contains("999.0.0.1"), "{}", f.message);
        }
        Err(other) => panic!("{other:?}"),
        Ok(_) => panic!("opened"),
    }
    assert!(opened_as(&client).is_empty(), "nothing was sent");
}

#[tokio::test]
async fn the_hints_a_session_recorded_go_with_its_first_request() {
    let client = client();
    let mut asked = AskedByOrigin::new();
    asked.insert("https://a.com".into(), [Hint::Arch].into());
    let ctx = ctx(Some(captured_by((*built_in()).clone(), asked)));
    let opened = open(&ctx, &client, &client).unwrap();
    opened
        .session
        .send(HttpRequest::navigation(URL))
        .await
        .unwrap();
    let sent = client.sent.lock().unwrap();
    assert!(
        sent[0]
            .client_headers
            .0
            .iter()
            .any(|(n, v)| n == "sec-ch-ua-arch" && v.is_some()),
        "asked before this step: sent from its first request"
    );
}

/// The copy this crate's tests and nr-testing keep is the identity light presents.
#[test]
fn the_tests_copy_of_the_built_in_identity_is_it() {
    assert_eq!(*built_in(), *crate::interfaces::bundle::sample::built_in());
}

#[test]
fn an_engine_is_not_assembled_without_the_built_in_identity() {
    assert!(check(&client()).is_ok());
    let err = check(&Client::default()).unwrap_err();
    assert!(
        err.to_string().contains("Chrome 158.0.8127.88 on Linux"),
        "{err}"
    );
}

fn names(headers: &ClientHeaders) -> Vec<(&str, bool)> {
    headers
        .0
        .iter()
        .map(|(n, v)| (n.as_str(), v.is_some()))
        .collect()
}

#[test]
fn a_navigation_sends_the_browsers_headers_in_its_order() {
    let identity = built_in();
    let headers = compose(&identity, Requester::Navigation, URL, &BTreeSet::new()).unwrap();
    let recorded: Vec<(&str, bool)> = identity
        .headers
        .iter()
        .map(|(n, _)| (n.as_str(), n != "cookie"))
        .collect();
    // `cookie` holds its place, the jar's cookies go there.
    assert_eq!(names(&headers), recorded);
    for ((name, value), (n, v)) in headers.0.iter().zip(&identity.headers) {
        if n != "cookie" {
            assert_eq!(
                (name.as_str(), value.as_ref().unwrap().to_str().unwrap()),
                (n.as_str(), v.as_str())
            );
        }
    }
}

#[test]
fn a_pages_request_gets_only_who_the_client_is() {
    let headers = compose(&built_in(), Requester::Page, URL, &BTreeSet::new()).unwrap();
    let written: Vec<&str> = names(&headers)
        .into_iter()
        .filter(|(_, own)| *own)
        .map(|(n, _)| n)
        .collect();
    assert_eq!(
        written,
        vec![
            "sec-ch-ua",
            "sec-ch-ua-mobile",
            "sec-ch-ua-platform",
            "user-agent",
            "accept-encoding",
            "accept-language"
        ]
    );
    // The page's own (accept, sec-fetch-*...) keep their places.
    assert_eq!(headers.0.len(), built_in().headers.len());
}

#[test]
fn asked_hints_go_where_chrome_puts_them() {
    let fixture: serde_json::Value = serde_json::from_str(HINTED).unwrap();
    let asked: BTreeSet<Hint> = fixture["accept_ch"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| Hint::named(t.as_str().unwrap()).unwrap())
        .collect();
    assert_eq!(asked.len(), 8);
    let browser: Vec<(String, String)> =
        serde_json::from_value(fixture["headers"].clone()).unwrap();
    let headers = compose(&built_in(), Requester::Navigation, URL, &asked).unwrap();
    let light: Vec<(String, String)> = headers
        .0
        .iter()
        .filter_map(|(n, v)| Some((n.to_string(), v.as_ref()?.to_str().unwrap().to_string())))
        .collect();
    // The browser's was its second navigation.
    let common = |a: &[(String, String)], b: &[(String, String)]| -> Vec<(String, String)> {
        a.iter()
            .filter(|(n, _)| b.iter().any(|(m, _)| m == n))
            .filter(|(n, _)| !n.starts_with("sec-fetch-"))
            .cloned()
            .collect()
    };
    let (ours, chromes) = (common(&light, &browser), common(&browser, &light));
    assert_eq!(ours, chromes);
    for hint in &asked {
        assert!(ours.iter().any(|(n, _)| n == hint.header()), "{hint:?}");
    }
}

/// The headers of `headers` the client writes itself, with their values.
fn own(headers: &ClientHeaders) -> Vec<(&str, &str)> {
    headers
        .0
        .iter()
        .filter_map(|(n, v)| Some((n.as_str(), v.as_ref()?.to_str().unwrap())))
        .collect()
}

#[test]
fn to_an_origin_that_is_not_secure_what_chrome_sends_there() {
    let identity = built_in();
    let none = BTreeSet::new();
    // Chrome 158's navigation to a plain-HTTP origin by IP address.
    let navigation = compose(
        &identity,
        Requester::Navigation,
        "http://nr-bench-origin:8081/",
        &none,
    )
    .unwrap();
    let named: Vec<(&str, bool)> = names(&navigation);
    assert_eq!(
        named,
        vec![
            ("upgrade-insecure-requests", true),
            ("user-agent", true),
            ("accept", true),
            ("accept-encoding", true),
            ("accept-language", true),
            ("cookie", false),
        ]
    );
    let encoding = |h: &ClientHeaders| {
        own(h)
            .into_iter()
            .find(|(n, _)| *n == "accept-encoding")
            .unwrap()
            .1
            .to_string()
    };
    assert_eq!(encoding(&navigation), "gzip, deflate");
    // A rendered page's request there: who the client is, nothing more.
    let page = compose(&identity, Requester::Page, "http://10.0.0.1/app.js", &none).unwrap();
    let written: Vec<&str> = own(&page).into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        written,
        vec!["user-agent", "accept-encoding", "accept-language"]
    );
    // Loopback is secure: everything but `priority`, which HTTP/1.1 has not.
    let local = compose(
        &identity,
        Requester::Navigation,
        "http://localhost:8080/",
        &none,
    )
    .unwrap();
    let expected: Vec<(&str, bool)> = identity
        .headers
        .iter()
        .filter(|(n, _)| n != "priority")
        .map(|(n, _)| (n.as_str(), n != "cookie"))
        .collect();
    assert_eq!(names(&local), expected);
    assert_eq!(encoding(&local), "gzip, deflate, br, zstd");
    // And over HTTPS the whole recorded navigation.
    let secure = compose(&identity, Requester::Navigation, URL, &none).unwrap();
    assert_eq!(secure.0.len(), identity.headers.len());
}

#[test]
fn an_identity_header_that_is_no_header_is_named() {
    let none = BTreeSet::new();
    let mut named = (*built_in()).clone();
    named.headers.push(("bad name".into(), "v".into()));
    let err = compose(&named, Requester::Navigation, URL, &none).unwrap_err();
    assert!(
        chain(&err)
            .to_string()
            .contains("`bad name` is no header name"),
        "{err}"
    );

    let mut valued = (*built_in()).clone();
    valued.headers[0].1 = "line\nbreak".into();
    let first = valued.headers[0].0.clone();
    let err = compose(&valued, Requester::Navigation, URL, &none).unwrap_err();
    assert!(
        chain(&err)
            .to_string()
            .contains(&format!("the value of `{first}`")),
        "{err}"
    );

    let mut hinted = (*built_in()).clone();
    hinted.client_hints.model = "line\nbreak".into();
    let asked = BTreeSet::from([Hint::Model]);
    let err = compose(&hinted, Requester::Navigation, URL, &asked).unwrap_err();
    assert!(
        chain(&err).to_string().contains("makes no header value"),
        "{err}"
    );
}

#[tokio::test]
async fn a_session_is_presented_with_its_browsers_own_values() {
    // The browser that captured the session differs from the built-in one in its user agent and
    // languages (same transport).
    let mut captured = (*built_in()).clone();
    for (name, value) in &mut captured.headers {
        match name.as_str() {
            "user-agent" => *value = "Mozilla/5.0 (the session's browser)".into(),
            "accept-language" => *value = "de-DE,de;q=0.9".into(),
            _ => {}
        }
    }
    let client = client();
    let session = captured_by(captured, AskedByOrigin::new());
    let opened = open(&ctx(Some(session)), &client, &client).unwrap();
    opened
        .session
        .send(HttpRequest::navigation(URL))
        .await
        .unwrap();
    let mut page = HttpRequest::navigation("https://a.com/app.js");
    page.requester = Requester::Page;
    opened.session.send(page).await.unwrap();
    let sent = client.sent.lock().unwrap();
    for req in sent.iter() {
        let headers = own(&req.client_headers);
        assert!(headers.contains(&("user-agent", "Mozilla/5.0 (the session's browser)")));
        assert!(headers.contains(&("accept-language", "de-DE,de;q=0.9")));
    }
}

fn accept_ch(value: &'static str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("accept-ch", HeaderValue::from_static(value));
    headers
}

#[tokio::test]
async fn hints_asked_by_the_navigation_go_with_the_pages_requests() {
    let mut client = client();
    client.answer = accept_ch("Sec-CH-UA-Arch");
    let opened = open(&ctx(None), &client, &client).unwrap();
    opened
        .session
        .send(HttpRequest::navigation("https://a.com/x"))
        .await
        .unwrap();
    let mut page = HttpRequest::navigation("https://a.com/app.js");
    page.requester = Requester::Page;
    opened.session.send(page).await.unwrap();

    let sent = client.sent.lock().unwrap();
    let arch = |req: &HttpRequest| {
        req.client_headers
            .0
            .iter()
            .find(|(n, _)| n == "sec-ch-ua-arch")
            .map(|(_, v)| v.clone().unwrap())
    };
    assert_eq!(arch(&sent[0]), None);
    assert_eq!(arch(&sent[1]), Some(HeaderValue::from_static("\"arm\"")));
}

#[test]
fn an_address_that_does_not_parse_is_refused() {
    let refused = compose(
        &built_in(),
        Requester::Navigation,
        "no address",
        &BTreeSet::new(),
    );
    assert!(
        matches!(
            &refused,
            Err(ScrapeError::Network { kind: crate::interfaces::NetError::Request, message, .. })
                if message.contains("is no address")
        ),
        "{refused:?}"
    );
}
