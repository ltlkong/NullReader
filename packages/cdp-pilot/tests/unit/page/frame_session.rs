use serde_json::json;

use super::*;

#[test]
fn a_command_and_its_carrier_as_cdp_takes_them() {
    let sent: serde_json::Value = serde_json::from_str(&message(
        3,
        "Emulation.setTimezoneOverride",
        &json!({"timezoneId": "America/Vancouver"}),
    ))
    .unwrap();
    assert_eq!(
        sent,
        json!({
            "id": 3,
            "method": "Emulation.setTimezoneOverride",
            "params": {"timezoneId": "America/Vancouver"}
        })
    );
    let carrier = SendMessageToTarget {
        message: "{}".into(),
        session_id: "S".into(),
    };
    assert_eq!(carrier.identifier(), "Target.sendMessageToTarget");
    assert_eq!(
        serde_json::to_value(&carrier).unwrap(),
        json!({"message": "{}", "sessionId": "S"})
    );
}

#[test]
fn a_frames_message_reads_as_an_answer_or_an_event() {
    assert_eq!(
        read(r#"{"id":1,"result":{"a":1}}"#),
        Some(Read::Answer(1, Ok(json!({"a": 1}))))
    );
    assert_eq!(
        read(r#"{"id":2,"error":{"code":-32000,"message":"Invalid timezone"}}"#),
        Some(Read::Answer(
            2,
            Err(json!({"code": -32000, "message": "Invalid timezone"}))
        ))
    );
    // An answer with no result reads as an empty one.
    assert_eq!(
        read(r#"{"id":4}"#),
        Some(Read::Answer(4, Ok(serde_json::Value::Null)))
    );
    assert_eq!(
        read(r#"{"method":"Page.loadEventFired","params":{"timestamp":1}}"#),
        Some(Read::Event(FrameEvent {
            method: "Page.loadEventFired".into(),
            params: json!({"timestamp": 1}),
        }))
    );
    // Not CDP at all, or neither.
    assert_eq!(read("not json"), None);
    assert_eq!(read("{}"), None);
}

/// A frame's message is read as the browser writes it: a string cut inside a pair (a page's text
/// a script cut short) reads with the replacement character, not as no message.
#[test]
fn a_frames_message_with_a_lone_surrogate_is_read() {
    assert_eq!(
        read(r#"{"id":5,"result":{"result":{"type":"string","value":"cut \ud83d"}}}"#),
        Some(Read::Answer(
            5,
            Ok(json!({"result": {"type": "string", "value": "cut \u{fffd}"}}))
        ))
    );
}

#[test]
fn what_a_session_reads_goes_to_who_waits_for_it_until_it_ends() {
    let mut shared = Shared::default();
    let (tell, mut answer) = oneshot::channel();
    shared.waiting.insert(7, tell);
    let (events, mut heard) = mpsc::unbounded_channel();
    shared.events = Some(events);
    // An answer no one waits for is dropped.
    shared.take(Read::Answer(8, Ok(json!(1))));
    shared.take(Read::Answer(7, Ok(json!(2))));
    assert_eq!(answer.try_recv().unwrap(), Ok(json!(2)));
    let event = FrameEvent {
        method: "Network.dataReceived".into(),
        params: json!({}),
    };
    shared.take(Read::Event(event.clone()));
    assert_eq!(heard.try_recv().unwrap(), event);
    // Ended: who waits is told, and the events end.
    let (tell, mut answer) = oneshot::channel();
    shared.waiting.insert(9, tell);
    shared.end();
    assert!(shared.ended);
    assert!(answer.try_recv().is_err());
    assert!(heard.try_recv().is_err());
    assert!(heard.is_closed());
}
