use super::*;

#[test]
fn describing_a_type_action_leaves_out_the_text() {
    let action = Action::Type {
        selector: "#pw".into(),
        text: "hunter2".into(),
        optional: false,
    };
    let described = action.describe();
    assert!(!described.contains("hunter2"), "{described}");
    assert!(described.contains("#pw") && described.contains("7 chars"));
}

#[test]
fn an_optional_action_is_written_and_described_as_one() {
    let optional: Action = serde_json::from_value(
        serde_json::json!({"type": "click", "selector": "#more", "optional": true}),
    )
    .unwrap();
    assert!(optional.optional());
    assert_eq!(optional.describe(), "click \"#more\" (optional)");
    let plain: Action =
        serde_json::from_value(serde_json::json!({"type": "click", "selector": "#more"})).unwrap();
    assert!(!plain.optional());
    assert_eq!(
        serde_json::to_value(&plain).unwrap(),
        serde_json::json!({"type": "click", "selector": "#more"}),
        "not optional is not written"
    );
    assert!(
        serde_json::from_value::<Action>(serde_json::json!({"type": "scroll", "optional": true}))
            .is_err(),
        "only an action with a target is optional"
    );
}

#[test]
fn a_verb_is_written_as_its_action_is_tagged() {
    for verb in Verb::ALL {
        assert_eq!(
            serde_json::to_value(verb).unwrap(),
            serde_json::json!(verb.as_str())
        );
    }
    let press: Action = serde_json::from_str(r#"{"type":"press","key":"Enter"}"#).unwrap();
    assert_eq!(press.verb(), Verb::Press);
    assert_eq!(
        Verb::of(&[press.clone(), Action::Scroll { screens: None }, press]),
        [Verb::Press, Verb::Scroll]
    );
}

#[test]
fn an_action_is_well_formed_or_says_why_not() {
    let click = |selector: &str| Action::Click {
        selector: selector.into(),
        optional: false,
    };
    assert!(click("#ok").check().is_ok());
    assert_eq!(click(" ").check().unwrap_err(), "selector is empty");
    let long = click(&"a".repeat(MAX_TEXT_LEN + 1)).check().unwrap_err();
    assert!(long.contains("longer than"), "{long}");
    let scroll = |screens| Action::Scroll { screens };
    assert!(scroll(None).check().is_ok() && scroll(Some(40)).check().is_ok());
    let none = scroll(Some(0)).check().unwrap_err();
    assert!(none.contains("at least one screen"), "{none}");
    let visit = |url: &str| Action::Visit { url: url.into() };
    assert!(visit("https://example.com/a").check().is_ok());
    assert!(visit("/relative").check().unwrap_err().contains("absolute"));
    assert!(Action::Move { x: -1.0, y: 0.0 }.check().is_err());
    assert!(Action::Wait { ms: 1 }.check().is_ok());
}

#[test]
fn a_capture_is_written_with_its_name() {
    let capture: Action =
        serde_json::from_value(serde_json::json!({"type": "capture", "name": "page1"})).unwrap();
    assert_eq!(
        capture,
        Action::Capture {
            name: "page1".into()
        }
    );
    assert_eq!(capture.verb(), Verb::Capture);
    assert_eq!(capture.describe(), "capture \"page1\"");
    assert!(
        serde_json::from_value::<Action>(serde_json::json!({"type": "capture"})).is_err(),
        "its name is required"
    );
    let named = |name: &str| Action::Capture { name: name.into() };
    assert!(named("page1").check().is_ok());
    assert!(named(&"é".repeat(MAX_CAPTURE_NAME_CHARS)).check().is_ok());
    assert_eq!(named(" ").check().unwrap_err(), "name is empty");
    let long = named(&"a".repeat(MAX_CAPTURE_NAME_CHARS + 1))
        .check()
        .unwrap_err();
    assert!(long.contains("at most 100 characters"), "{long}");
}
