//! What a light step's session counts of its exit traffic (bytes as the client hands them).

use crate::interfaces::NetError;
use crate::interfaces::tool::{ClientHeaders, Requester};
use bytes::Bytes;
use http::header::{ACCEPT, CONTENT_LENGTH, CONTENT_TYPE, SET_COOKIE, USER_AGENT};
use http::{HeaderName, HeaderValue, Method};
use tokio::time::Instant;

use std::collections::BTreeSet;

use super::super::built_in;
use super::*;

/// The head every response of [`Answering`] carries.
fn response_head() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("text/html"));
    headers.insert(SET_COOKIE, HeaderValue::from_static("sid=1; Path=/"));
    headers
}

/// A session that answers every request with a body in chunks of these sizes, and fails a request
/// to `/fails`.
struct Answering(Vec<usize>);

#[async_trait]
impl HttpSession for Answering {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, ScrapeError> {
        if req.url.ends_with("/fails") {
            return Err(ScrapeError::network(NetError::Reset, "no response"));
        }
        let chunks: Vec<_> = self
            .0
            .iter()
            .map(|n| Ok(Bytes::from(vec![b'x'; *n])))
            .collect();
        Ok(HttpResponse {
            status: 200,
            headers: response_head(),
            final_url: req.url,
            headers_at: Instant::now(),
            body: futures::stream::iter(chunks).boxed(),
        })
    }

    fn state(&self) -> Result<SessionState, ScrapeError> {
        Ok(SessionState::default())
    }

    fn cookies_for(&self, _: &str) -> Result<Vec<(String, String)>, ScrapeError> {
        Ok(Vec::new())
    }
}

fn request(method: Method, url: &str, body: usize) -> HttpRequest {
    HttpRequest {
        method,
        body: (body > 0).then(|| Bytes::from(vec![b'b'; body])),
        ..HttpRequest::navigation(url)
    }
}

/// A light step's session over `inner`, presenting the built-in identity, counting into `traffic`.
fn step_session(inner: Answering, traffic: &Traffic) -> StepSession {
    StepSession::new(
        Arc::new(inner),
        built_in(),
        Arc::new(AskedHints::default()),
        traffic.clone(),
        None,
    )
}

/// The bytes of `req` as the session hands it over: with the built-in identity's headers.
fn handed(req: &HttpRequest) -> u64 {
    let mut req = req.clone();
    req.client_headers = compose(&built_in(), req.requester, &req.url, &BTreeSet::new()).unwrap();
    request_bytes(&req)
}

/// Every chunk of `resp`'s body, read.
async fn read(resp: HttpResponse) -> usize {
    resp.body
        .map(|c| c.unwrap().len())
        .collect::<Vec<_>>()
        .await
        .iter()
        .sum()
}

#[test]
fn a_head_counts_as_http_1_1_writes_it() {
    // "GET https://a.test/x HTTP/1.1\r\n\r\n" is 33 bytes, "accept: */*\r\n" 13.
    let mut req = request(Method::GET, "https://a.test/x", 0);
    req.headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
    assert_eq!(request_bytes(&req), 46);
    // The client's own headers with a value ("user-agent: ua\r\n", 16), not the places of the
    // requester's or the jar's.
    req.client_headers = ClientHeaders(vec![
        (USER_AGENT, Some(HeaderValue::from_static("ua"))),
        (ACCEPT, None),
        (HeaderName::from_static("cookie"), None),
    ]);
    req.cookies = vec![("a".into(), "1".into()), ("b".into(), "22".into())];
    req.body = Some(Bytes::from_static(b"12345"));
    req.requester = Requester::Page;
    assert_eq!(request_bytes(&req), 46 + 16 + 19 + 5);
    // "HTTP/1.1 204\r\n\r\n" is 16 bytes, "content-length: 0\r\n" 19, "set-cookie: a=b\r\n" 17.
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_LENGTH, HeaderValue::from_static("0"));
    headers.insert(SET_COOKIE, HeaderValue::from_static("a=b"));
    assert_eq!(response_head_bytes(204, &headers), 52);
    // Each value of a header is a line of its own.
    headers.append(SET_COOKIE, HeaderValue::from_static("c=d"));
    assert_eq!(response_head_bytes(204, &headers), 52 + 17);
}

#[tokio::test]
async fn a_light_step_counts_every_request_it_handed_over_and_every_response_its_session_brought() {
    let traffic = Traffic::default();
    let session = step_session(Answering(vec![700, 500]), &traffic);
    let sent = [
        request(Method::GET, "https://shop.test/item", 0),
        request(Method::GET, "https://shop.test/api/price", 0),
        request(Method::POST, "https://other.test/login", 300),
    ];
    for req in sent.clone() {
        let resp = session.send(req).await.unwrap();
        assert_eq!(read(resp).await, 1_200);
    }
    let failed = request(Method::POST, "https://shop.test/fails", 50);
    assert!(session.send(failed.clone()).await.is_err());
    let requests: u64 = sent.iter().chain([&failed]).map(handed).sum();
    assert_eq!(
        traffic.bytes(),
        requests + 3 * (response_head_bytes(200, &response_head()) + 1_200),
        "a request counts whether or not a response came"
    );
}

#[tokio::test]
async fn a_body_counts_chunk_by_chunk_as_it_comes_and_spends_the_step_within_a_chunk() {
    let req = request(Method::GET, "https://shop.test/video", 0);
    let head = handed(&req) + response_head_bytes(200, &response_head());
    let traffic = Traffic::new(head + 1_500);
    let session = step_session(Answering(vec![1_000, 1_000, 1_000]), &traffic);
    let mut body = session.send(req).await.unwrap().body;
    assert_eq!(
        traffic.bytes(),
        head,
        "its head as it came, none of its body yet"
    );
    body.next().await.unwrap().unwrap();
    assert_eq!(traffic.bytes(), head + 1_000);
    assert!(!traffic.is_spent());
    body.next().await.unwrap().unwrap();
    assert_eq!(traffic.bytes(), head + 2_000);
    assert!(traffic.is_spent());
}

/// A reply is read whole however large (no client caps it).
#[tokio::test]
async fn a_reply_over_8_mib_is_read_whole_and_the_steps_traffic_is_its_one_bound() {
    use futures::FutureExt;
    const MIB: usize = 1024 * 1024;
    let large = vec![MIB; 9];
    let traffic = Traffic::new(nr_shared::tasks::TRAFFIC_LIMIT_BYTES);
    let session = step_session(Answering(large.clone()), &traffic);
    let resp = session
        .send(request(Method::GET, "https://shop.test/app.js", 0))
        .await
        .unwrap();
    assert_eq!(read(resp).await, 9 * MIB, "delivered whole");
    assert!(!traffic.is_spent());

    let given = 8 * MIB as u64;
    let traffic = Traffic::new(given);
    let session = step_session(Answering(large), &traffic);
    let mut body = session
        .send(request(Method::GET, "https://shop.test/app.js", 0))
        .await
        .unwrap()
        .body;
    let mut read = 0;
    while traffic.spent().now_or_never().is_none() {
        read += body.next().await.unwrap().unwrap().len();
    }
    assert_eq!(
        read,
        8 * MIB,
        "spent as the reply passed what the step was given"
    );
    assert_eq!(traffic.spent().now_or_never(), Some(given));
}
