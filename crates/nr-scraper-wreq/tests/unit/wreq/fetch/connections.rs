//! A visitor's connections are its own, a request kept to those open makes none, and their close
//! is told by the connections themselves.

use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use futures::{FutureExt, StreamExt};
use nr_scraper::interfaces::tool::{HttpClient, HttpRequest};
use nr_scraper::interfaces::{EngineNotes, NetError, Traffic};
use nr_testing::light::IDENTITY;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::WreqClient;
use super::*;

/// A server on loopback answering every request over HTTP/1.1, its connections kept open; with
/// how many connections it took.
async fn serving() -> (u16, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let accepted = Arc::new(AtomicUsize::new(0));
    let counted = accepted.clone();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                loop {
                    let mut head = Vec::new();
                    while !head.ends_with(b"\r\n\r\n") {
                        let n = stream.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        head.extend_from_slice(&buf[..n]);
                    }
                    let reply = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
                    if stream.write_all(reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (port, accepted)
}

fn ctx(url: &str) -> FetchContext {
    let job = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole",
        "url": url, "site": {"origin": url.trim_end_matches('/'), "template": null},
        "proxy": {"id": "local", "kind": "local", "url": null},
        "route": {"state": "new"}, "capture_session": false, "actions": [], "deadline_at_ms": 0,
        "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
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

/// A navigation of `url` on `connections`, `kept_only` or not, read whole: what it failed as, if it
/// failed.
async fn navigate(
    connections: &dyn Connections,
    url: &str,
    kept_only: bool,
) -> Result<(), NetError> {
    let session = connections.session(&ctx(url), &IDENTITY).unwrap();
    let request = HttpRequest {
        kept_only,
        ..HttpRequest::navigation(url)
    };
    match session.send(request).await {
        Ok(resp) => {
            resp.body.for_each(|_| async {}).await;
            Ok(())
        }
        Err(ScrapeError::Network { kind, .. }) => Err(kind),
        Err(other) => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_request_kept_to_the_connections_open_makes_none() {
    let (port, accepted) = serving().await;
    let url = format!("http://127.0.0.1:{port}/x");
    let client = WreqClient::new().unwrap();
    let visitor = client.connections().unwrap();
    let fresh = visitor.bytes();

    assert_eq!(
        navigate(visitor.as_ref(), &url, true).await,
        Err(NetError::NotKept),
        "none open yet"
    );
    assert_eq!(accepted.load(Ordering::SeqCst), 0, "nothing went out");
    assert_eq!(visitor.bytes(), fresh, "none made");

    navigate(visitor.as_ref(), &url, false).await.unwrap();
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
    let one = visitor.bytes();
    assert!(one > fresh, "a connection made weighs");

    navigate(visitor.as_ref(), &url, true).await.unwrap();
    assert_eq!(accepted.load(Ordering::SeqCst), 1, "on the one kept open");
    assert_eq!(visitor.bytes(), one);
}

/// A server on loopback answering one request over HTTP/1.1, its connection kept open until
/// `close` is told, then closed.
async fn serving_until(close: tokio::sync::oneshot::Receiver<()>) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            let n = stream.read(&mut buf).await.unwrap();
            head.extend_from_slice(&buf[..n]);
        }
        let reply = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok";
        stream.write_all(reply).await.unwrap();
        let _ = close.await;
        drop(stream);
    });
    port
}

/// The visitor's connections tell their close as the peer closes the last open, with nothing sent
/// on it: an idle connection reads the close at once.
#[tokio::test]
async fn the_close_of_the_last_connection_open_is_told_by_it() {
    let (close, told) = tokio::sync::oneshot::channel();
    let port = serving_until(told).await;
    let url = format!("http://127.0.0.1:{port}/x");
    let visitor = WreqClient::new().unwrap().connections().unwrap();
    assert!(visitor.closed().now_or_never().is_some(), "none open yet");

    navigate(visitor.as_ref(), &url, false).await.unwrap();
    let closed = visitor.closed();
    assert!(visitor.closed().now_or_never().is_none(), "one open");
    close.send(()).unwrap();
    closed.await;
    assert_eq!(
        navigate(visitor.as_ref(), &url, true).await,
        Err(NetError::NotKept),
        "none kept"
    );
}

#[tokio::test]
async fn a_new_visitor_shares_no_connection() {
    let (port, accepted) = serving().await;
    let url = format!("http://127.0.0.1:{port}/x");
    let client = WreqClient::new().unwrap();
    let first = client.connections().unwrap();
    navigate(first.as_ref(), &url, false).await.unwrap();

    let second = client.connections().unwrap();
    assert_eq!(
        navigate(second.as_ref(), &url, true).await,
        Err(NetError::NotKept),
        "the first visitor's connection is its own"
    );
    navigate(second.as_ref(), &url, false).await.unwrap();
    assert_eq!(accepted.load(Ordering::SeqCst), 2, "one each");
}
