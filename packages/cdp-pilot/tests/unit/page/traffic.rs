use super::*;

/// The event as Chrome carries it in `Target.receivedMessageFromTarget`.
fn event(message: &str) -> FrameEvent {
    serde_json::from_str(message).unwrap()
}

#[test]
fn a_frames_network_events_read_as_what_crossed() {
    let sent = r#"{"method":"Network.requestWillBeSentExtraInfo","params":{"requestId":"9.12","associatedCookies":[],"headers":{":method":"GET",":path":"/a.js","accept":"*/*","cookie":"a=1\nb=2"},"connectTiming":{"requestTime":1.5}}}"#;
    assert_eq!(
        crossing_of(&event(sent)),
        Some(Crossing::Sent {
            id: "9.12".into(),
            headers: vec![
                (":method".into(), "GET".into()),
                (":path".into(), "/a.js".into()),
                ("accept".into(), "*/*".into()),
                ("cookie".into(), "a=1".into()),
                ("cookie".into(), "b=2".into()),
            ],
        })
    );
    let chunk = r#"{"method":"Network.dataReceived","params":{"requestId":"9.12","timestamp":2.0,"dataLength":4096,"encodedDataLength":1200}}"#;
    assert_eq!(
        crossing_of(&event(chunk)),
        Some(Crossing::Chunk {
            id: "9.12".into(),
            encoded: 1200
        })
    );
    let finished = r#"{"method":"Network.loadingFinished","params":{"requestId":"9.12","timestamp":2.1,"encodedDataLength":1534.0}}"#;
    assert_eq!(
        crossing_of(&event(finished)),
        Some(Crossing::Finished {
            id: "9.12".into(),
            encoded: 1534
        })
    );
    let failed = r#"{"method":"Network.loadingFailed","params":{"requestId":"9.13","timestamp":2.2,"type":"Script","errorText":"net::ERR_FAILED"}}"#;
    assert_eq!(
        crossing_of(&event(failed)),
        Some(Crossing::Failed { id: "9.13".into() })
    );
    let text = r#"{"method":"Network.webSocketFrameReceived","params":{"requestId":"9.14","timestamp":3.0,"response":{"opcode":1,"mask":false,"payloadData":"héllo"}}}"#;
    assert_eq!(
        crossing_of(&event(text)),
        Some(Crossing::Frame { bytes: 6 })
    );
    let binary = r#"{"method":"Network.webSocketFrameSent","params":{"requestId":"9.14","timestamp":3.1,"response":{"opcode":2,"mask":true,"payloadData":"AAEC"}}}"#;
    assert_eq!(
        crossing_of(&event(binary)),
        Some(Crossing::Frame { bytes: 3 })
    );
}

#[test]
fn what_is_no_network_event_tells_nothing() {
    assert_eq!(
        crossing_of(&event(
            r#"{"method":"Network.responseReceived","params":{"requestId":"1"}}"#
        )),
        None
    );
    // One of its events that does not read is said, and tells nothing.
    assert_eq!(
        crossing_of(&event(
            r#"{"method":"Network.dataReceived","params":{"timestamp":1}}"#
        )),
        None
    );
}

#[test]
fn a_binary_frames_payload_counts_its_decoded_bytes() {
    assert_eq!(payload_bytes(2.0, ""), 0);
    assert_eq!(payload_bytes(2.0, "AA=="), 1);
    assert_eq!(payload_bytes(2.0, "AAA="), 2);
    assert_eq!(payload_bytes(2.0, "AAAA"), 3);
    assert_eq!(payload_bytes(1.0, "AA=="), 4);
}
