//! A reply is read whole, however large: no client caps it.

use std::time::Duration;

use futures::StreamExt;
use nr_scraper::interfaces::tool::{HttpClient, HttpRequest};
use nr_scraper::interfaces::{EngineNotes, FetchContext, Traffic};
use nr_testing::light::IDENTITY;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::WreqClient;

/// More than the 8 MiB a reply was once capped at.
const LARGE: usize = 9 * 1024 * 1024;

/// A server on loopback that answers one request over HTTP/1.1 with a body of `len` bytes.
async fn answering(len: usize) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut head = Vec::new();
        let mut buf = [0u8; 1024];
        while !head.ends_with(b"\r\n\r\n") {
            let n = stream.read(&mut buf).await.unwrap();
            assert!(n > 0, "the request ended before its head");
            head.extend_from_slice(&buf[..n]);
        }
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/javascript\r\ncontent-length: {len}\r\n\r\n"
        );
        stream.write_all(reply.as_bytes()).await.unwrap();
        stream.write_all(&vec![b'a'; len]).await.unwrap();
    });
    port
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

#[tokio::test]
async fn a_reply_over_8_mib_is_read_whole() {
    let url = format!("http://127.0.0.1:{}/app.js", answering(LARGE).await);
    let client = WreqClient::new().unwrap();
    let session = client
        .connections()
        .unwrap()
        .session(&ctx(&url), &IDENTITY)
        .unwrap();
    let resp = session.send(HttpRequest::navigation(&url)).await.unwrap();
    assert_eq!(resp.status, 200);
    let mut read = 0;
    let mut body = resp.body;
    while let Some(chunk) = body.next().await {
        read += chunk.unwrap().len();
    }
    assert_eq!(read, LARGE);
}
