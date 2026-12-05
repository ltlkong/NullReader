//! Forwarding against scripted services, on loopback ports.

use axum::http::Request;
use serde_json::{Value, json};

use super::scripted_upstream::{ScriptedUpstream, unreachable};
use super::*;

/// The body limit of the requests here.
const LIMIT: usize = 64;

fn worker_at(url: &str) -> Upstream {
    Upstream::new("worker", url, client().unwrap(), Duration::from_secs(125))
}

async fn read(resp: Response) -> (StatusCode, HeaderMap, Bytes) {
    let status = resp.status();
    let headers = resp.headers().clone();
    let body = axum::body::to_bytes(resp.into_body(), usize::MAX)
        .await
        .unwrap();
    (status, headers, body)
}

fn json_of(body: &Bytes) -> Value {
    serde_json::from_slice(body).unwrap()
}

#[tokio::test]
async fn a_request_goes_on_and_its_answer_comes_back_as_they_came() {
    let service = ScriptedUpstream::echo("worker").await;
    let req = Request::put("/v1/seeds/kind-a/set-a?x=1&y=two%20words")
        .header("content-type", "application/json")
        .header("x-request-id", "req-1")
        .header("x-custom", "first")
        .header("x-custom", "second")
        .body(Body::from(r#"{"files":{}}"#))
        .unwrap();
    let (status, headers, body) = read(worker_at(&service.url).forward(req, LIMIT).await).await;
    assert_eq!(status, StatusCode::IM_A_TEAPOT);
    assert_eq!(headers["x-upstream"], "worker");
    assert_eq!(headers["x-answer"], "as-it-came");
    assert_eq!(body, r#"{"files":{}}"#);

    let heard = service.heard();
    assert_eq!(heard.len(), 1);
    let heard = &heard[0];
    assert_eq!(heard.method, "PUT");
    assert_eq!(heard.uri, "/v1/seeds/kind-a/set-a?x=1&y=two%20words");
    assert_eq!(heard.headers["content-type"], "application/json");
    assert_eq!(heard.headers["x-request-id"], "req-1");
    let custom: Vec<&str> = heard
        .headers
        .get_all("x-custom")
        .iter()
        .map(|v| v.to_str().unwrap())
        .collect();
    assert_eq!(custom, ["first", "second"]);
    assert_eq!(heard.body, r#"{"files":{}}"#);
}

#[tokio::test]
async fn a_request_with_no_body_goes_on_with_none() {
    let service = ScriptedUpstream::echo("worker").await;
    let req = Request::delete("/v1/proxies/isp-1")
        .body(Body::empty())
        .unwrap();
    let (status, _, body) = read(worker_at(&service.url).forward(req, LIMIT).await).await;
    assert_eq!(status, StatusCode::IM_A_TEAPOT);
    assert!(body.is_empty());
    let heard = &service.heard()[0];
    assert_eq!(
        (heard.method.as_str(), heard.uri.as_str()),
        ("DELETE", "/v1/proxies/isp-1")
    );
    assert!(heard.body.is_empty());
}

#[tokio::test]
async fn what_belongs_to_one_connection_and_the_host_stay_behind() {
    let service = ScriptedUpstream::echo("worker").await;
    let req = Request::get("/v1/proxies")
        .header("host", "gateway.example")
        .header("connection", "x-hop")
        .header("x-hop", "1")
        .header("keep-alive", "timeout=5")
        .header("te", "trailers")
        .header("upgrade", "websocket")
        .header("x-end", "2")
        .body(Body::empty())
        .unwrap();
    let (status, _, _) = read(worker_at(&service.url).forward(req, LIMIT).await).await;
    assert_eq!(status, StatusCode::IM_A_TEAPOT);
    let heard = &service.heard()[0];
    for gone in ["x-hop", "keep-alive", "te", "upgrade"] {
        assert!(!heard.headers.contains_key(gone), "{gone}");
    }
    assert_eq!(heard.headers["x-end"], "2");
    assert_eq!(
        heard.headers["host"],
        service.url.trim_start_matches("http://")
    );
}

#[tokio::test]
async fn a_body_larger_than_its_route_takes_is_not_forwarded() {
    let service = ScriptedUpstream::echo("worker").await;
    let worker = worker_at(&service.url);

    // Its length declared: refused before anything is sent.
    let declared = Request::post("/v1/proxies")
        .header("content-type", "application/json")
        .header("content-length", (LIMIT + 1).to_string())
        .body(Body::from(vec![b'x'; LIMIT + 1]))
        .unwrap();
    let (status, _, body) = read(worker.forward(declared, LIMIT).await).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(
        json_of(&body),
        json!({"error": {"code": "body_too_large", "message": "the request body is larger than 64 bytes"}})
    );
    assert!(service.heard().is_empty());

    // Streamed with no length: cut where it passes the limit.
    let over = futures::stream::iter([
        Ok::<_, std::io::Error>(Bytes::from(vec![b'x'; LIMIT])),
        Ok(Bytes::from_static(b"y")),
    ]);
    let streamed = Request::post("/v1/proxies")
        .body(Body::from_stream(over))
        .unwrap();
    let (status, _, body) = read(worker.forward(streamed, LIMIT).await).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_of(&body)["error"]["code"], "body_too_large");

    // Streamed up to the limit: it goes on whole.
    let within = futures::stream::iter([
        Ok::<_, std::io::Error>(Bytes::from(vec![b'x'; LIMIT / 2])),
        Ok(Bytes::from(vec![b'y'; LIMIT / 2])),
    ]);
    let streamed = Request::post("/v1/proxies")
        .body(Body::from_stream(within))
        .unwrap();
    let (status, _, body) = read(worker.forward(streamed, LIMIT).await).await;
    assert_eq!(status, StatusCode::IM_A_TEAPOT);
    assert_eq!(body.len(), LIMIT);
    let heard = service.heard();
    assert_eq!(heard.last().unwrap().body, body);
}

#[tokio::test]
async fn a_service_that_cannot_be_reached_is_a_bad_gateway() {
    let req = Request::get("/v1/tasks/x").body(Body::empty()).unwrap();
    let (status, _, body) = read(worker_at(&unreachable().await).forward(req, LIMIT).await).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        json_of(&body),
        json!({"error": {"code": "upstream_unavailable", "message": "the worker cannot be reached, retry later"}})
    );
}

/// The paused clock runs on to the time-out once nothing else can happen: no real time passes.
#[tokio::test(start_paused = true)]
async fn a_service_that_does_not_answer_in_time_is_a_gateway_timeout() {
    let service = ScriptedUpstream::silent().await;
    let planner = Upstream::new(
        "planner",
        &service.url,
        client().unwrap(),
        Duration::from_secs(1),
    );
    let req = Request::post("/v1/scrape")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let (status, _, body) = read(planner.forward(req, LIMIT).await).await;
    assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
    assert_eq!(
        json_of(&body),
        json!({"error": {"code": "upstream_timeout", "message": "the planner did not answer within 1000 ms"}})
    );
}
