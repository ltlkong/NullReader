//! chromey's connection to a browser writes a command however large, and reads every message as
//! the browser writes it.

#![allow(clippy::unwrap_used, reason = "a test: a failed unwrap fails it")]

use std::borrow::Cow;

use chromey::Connection;
use chromey::cdp::{CdpEvent, CdpEventMessage};
use chromey::conn::replace_lone_surrogates;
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

/// A `Fetch.requestPaused` as Chrome writes it for a page's binary POST (the shape of Kasada's
/// `/tl` on realtor): its `postData` holds lone surrogate escapes beside a pair, and a header
/// holds a pair.
const PAUSED: &str = r#"{"method":"Fetch.requestPaused","params":{"requestId":"interception-job-7.0","request":{"url":"https://www.realtor.com/149e9513/2d206a39/tl","method":"POST","headers":{"Content-Type":"application/octet-stream","X-Pair":"\ud83d\ude00"},"postData":"\u0002\udbae\u0011x\ud83d\ude00\udc01","hasPostData":true,"postDataEntries":[{"bytes":"AvO6rhF4"}],"initialPriority":"High","referrerPolicy":"strict-origin-when-cross-origin"},"frameId":"F","resourceType":"XHR","networkId":"7.2"}}"#;

#[test]
fn a_lone_surrogates_escape_reads_as_the_replacement_character_and_a_pair_as_it_is() {
    let read = replace_lone_surrogates(PAUSED.as_bytes());
    assert!(matches!(read, Cow::Owned(_)));
    let expected = PAUSED
        .replace(r"\udbae", r"\ufffd")
        .replace(r"\udc01", r"\ufffd");
    assert_eq!(std::str::from_utf8(&read).unwrap(), expected);
    assert!(serde_json::from_str::<serde_json::Value>(PAUSED).is_err());
    let parsed: serde_json::Value = serde_json::from_slice(&read).unwrap();
    assert_eq!(
        parsed["params"]["request"]["postData"],
        "\u{2}\u{fffd}\u{11}x\u{1f600}\u{fffd}"
    );
}

#[test]
fn a_message_with_no_lone_surrogate_is_read_as_it_came() {
    for json in [
        r#"{"id":1,"result":{}}"#,
        // A pair, written in either case.
        r#"{"v":"\ud83d\ude00 \uD83D\uDE00"}"#,
        // A backslash escaped, then `udbae`: no escape of a surrogate.
        r#"{"v":"\\udbae"}"#,
        // Other escapes, and a `\u` cut short at the end of what came.
        r#"{"v":"\n\"\u0041\/"} \ud8"#,
    ] {
        assert!(
            matches!(replace_lone_surrogates(json.as_bytes()), Cow::Borrowed(read) if read == json.as_bytes()),
            "{json}"
        );
    }
}

#[test]
fn each_lone_surrogate_is_read_alone() {
    for (json, read) in [
        // A leading surrogate at the end of its string, one before a leading one in a pair, and a
        // trailing one alone, twice.
        (r#"["\uD800"]"#, r#"["\ufffd"]"#),
        (r#"["\ud800\ud83d\ude00"]"#, r#"["\ufffd\ud83d\ude00"]"#),
        (r#"["\ude00\ude00x"]"#, r#"["\ufffd\ufffdx"]"#),
        // An escaped backslash, then an escape of a lone one.
        (r#"["\\\udbae"]"#, r#"["\\\ufffd"]"#),
    ] {
        assert_eq!(
            std::str::from_utf8(&replace_lone_surrogates(json.as_bytes())).unwrap(),
            read,
            "{json}"
        );
    }
}

/// A paused request whose body Chrome wrote with lone surrogates reaches the caller: dropped, the
/// request would stay paused for good.
#[tokio::test]
async fn a_paused_request_whose_body_holds_lone_surrogates_is_read() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("ws://{}/devtools/browser/x", listener.local_addr().unwrap());
    let browser = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.unwrap();
        let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
        ws.send(WsMessage::Text(PAUSED.into())).await.unwrap();
        ws
    });
    let mut conn = Connection::<CdpEventMessage>::connect(&url).await.unwrap();
    let message = conn.next().await.unwrap().unwrap();
    let Message::Event(event) = message.as_ref() else {
        panic!("{message:?}");
    };
    let CdpEvent::FetchRequestPaused(paused) = &event.params else {
        panic!("{event:?}");
    };
    assert_eq!(paused.request_id.inner(), "interception-job-7.0");
    assert_eq!(paused.request.headers.inner()["X-Pair"], "\u{1f600}");
    let body = paused
        .request
        .post_data_entries
        .as_ref()
        .and_then(|entries| entries.first())
        .and_then(|entry| entry.bytes.as_ref());
    assert_eq!(body.map(AsRef::<str>::as_ref), Some("AvO6rhF4"));
    drop(browser.await.unwrap());
}
