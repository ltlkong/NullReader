use super::*;

#[test]
fn the_wrapped_command_and_its_carrier_as_cdp_takes_them() {
    let message: serde_json::Value = serde_json::from_str(
        &TargetCommand::set_timezone("America/Vancouver")
            .unwrap()
            .message(),
    )
    .unwrap();
    assert_eq!(
        message,
        serde_json::json!({
            "id": 1,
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
        serde_json::json!({"message": "{}", "sessionId": "S"})
    );
}

#[test]
fn the_frames_answer_is_read() {
    assert_eq!(answer(r#"{"id":1,"result":{}}"#), Some(Ok(())));
    let refused = answer(r#"{"id":1,"error":{"code":-32000,"message":"Invalid timezone"}}"#);
    assert!(refused.unwrap().unwrap_err().contains("Invalid timezone"));
    // An event of the frame, or not CDP at all: no answer.
    assert_eq!(
        answer(r#"{"method":"Page.loadEventFired","params":{}}"#),
        None
    );
    assert_eq!(answer("not json"), None);
}

#[tokio::test]
async fn a_frame_that_did_not_take_the_command_fails_its_round_only() {
    let frames = Arc::new(watch::Sender::new(Frames::default()));
    let watched = CrossSiteFrames {
        command: Arc::new(Mutex::new(TargetCommand::new("X.y", serde_json::json!({})))),
        frames: frames.clone(),
        _watch: AbortOnDrop(tokio::spawn(async {})),
    };
    assert_eq!(watched.applied().await, Ok(()));
    // Two frames on their way; the one that went away is fine, the one that refused fails the round
    // once nothing is on its way.
    frames.send_modify(Frames::started);
    frames.send_modify(Frames::started);
    frames.send_modify(|f| f.finished(Ok((0, Ok(())))));
    frames.send_modify(|f| f.finished(Ok((0, Err("refused".into())))));
    assert_eq!(
        watched.applied().await,
        Err(Error::Other("refused".to_string()))
    );
    // A new round starts clean, and an earlier round's frame failing later is not its failure.
    frames.send_modify(Frames::started);
    watched.set(TargetCommand::set_timezone("Europe/Paris").unwrap());
    frames.send_modify(|f| f.finished(Ok((0, Err("late".into())))));
    assert_eq!(watched.applied().await, Ok(()));
    // A frame's task that failed counts against the round.
    frames.send_modify(Frames::started);
    let mut failing = JoinSet::new();
    failing.spawn(async { panic!("the run panicked") });
    let joined = failing.join_next().await.unwrap();
    frames.send_modify(|f| f.finished(joined.map(|()| (1, Ok(())))));
    assert!(
        watched
            .applied()
            .await
            .unwrap_err()
            .to_string()
            .contains("the frame's task")
    );
}
