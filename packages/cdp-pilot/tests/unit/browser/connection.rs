//! chromey's connection to a browser writes a command however large.

#![allow(clippy::unwrap_used, reason = "a test: a failed unwrap fails it")]

use chromey::Connection;
use chromey::cdp::CdpEventMessage;
use chromey::types::Message;
use futures::{SinkExt, StreamExt};
use tokio::net::TcpListener;
use tokio_tungstenite::tungstenite::Message as WsMessage;

/// A body larger than the 4 MiB chromey capped its write buffer at.
const BODY_BYTES: usize = 6 << 20;

#[tokio::test]
async fn a_command_larger_than_any_cap_reaches_the_browser_and_is_answered() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/devtools/browser/x", listener.local_addr().unwrap());
    // The browser: reads one command and answers it.
    let browser = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
        let command = loop {
            if let WsMessage::Text(text) = ws.next().await.unwrap().unwrap() {
                break serde_json::from_str::<serde_json::Value>(&text).unwrap();
            }
        };
        let reply = serde_json::json!({ "id": command["id"], "result": {} });
        ws.send(WsMessage::Text(reply.to_string().into()))
            .await
            .unwrap();
        command
    });
    let mut conn = Connection::<CdpEventMessage>::connect(&url).await.unwrap();
    let body = "A".repeat(BODY_BYTES);
    let id = conn
        .submit_command(
            "Fetch.fulfillRequest".into(),
            None,
            serde_json::json!({ "requestId": "1", "responseCode": 200, "body": body }),
        )
        .unwrap();
    match conn.next().await.unwrap().unwrap().as_ref() {
        Message::Response(response) => assert_eq!(response.id, id),
        event @ Message::Event(_) => panic!("{event:?}"),
    }
    let command = browser.await.unwrap();
    assert_eq!(command["method"], "Fetch.fulfillRequest");
    assert_eq!(
        command["params"]["body"].as_str().map(str::len),
        Some(BODY_BYTES)
    );
}
