use super::*;
use strum::VariantArray as _;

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
    for &verb in Verb::VARIANTS {
        assert_eq!(
            serde_json::to_value(verb).unwrap(),
            serde_json::json!(verb.as_str())
        );
    }
    let press: Action = serde_json::from_str(r#"{"type":"press","key":"Enter"}"#).unwrap();
    assert_eq!(press.verb(), Some(Verb::Press));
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
    assert_eq!(capture.verb(), Some(Verb::Capture));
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

fn click(selector: &str) -> Action {
    Action::Click {
        selector: selector.into(),
        optional: false,
    }
}

#[test]
fn a_loop_is_written_with_its_times_and_actions() {
    let json = serde_json::json!({"type": "loop", "times": 10, "actions": [
        {"type": "capture", "name": "page"},
        {"type": "click", "selector": "a.pager-next"}
    ]});
    let looped: Action = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(
        looped,
        Action::Loop {
            times: 10,
            actions: vec![
                Action::Capture {
                    name: "page".into()
                },
                click("a.pager-next"),
            ],
        }
    );
    assert_eq!(serde_json::to_value(&looped).unwrap(), json);
    assert!(looped.check().is_ok());
    assert!(!looped.optional());
    assert_eq!(
        looped.describe(),
        "loop 10 times: capture \"page\", click \"a.pager-next\""
    );
    assert!(
        serde_json::from_value::<Action>(serde_json::json!({"type": "loop", "times": 2})).is_err(),
        "its actions are required"
    );
}

#[test]
fn a_loop_is_no_verb_and_its_actions_verbs_are_its() {
    let looped = Action::Loop {
        times: 2,
        actions: vec![click("#next"), Action::Scroll { screens: None }],
    };
    assert_eq!(looped.verb(), None);
    assert_eq!(
        Verb::of(&[Action::Press { key: "Tab".into() }, looped]),
        [Verb::Click, Verb::Press, Verb::Scroll]
    );
}

#[test]
fn a_loop_turns_one_to_fifty_times_and_does_not_nest() {
    let looped = |times, actions| Action::Loop { times, actions };
    assert!(looped(1, vec![click("#a")]).check().is_ok());
    assert!(looped(MAX_LOOP_TIMES, vec![click("#a")]).check().is_ok());
    for times in [0, MAX_LOOP_TIMES + 1] {
        let err = looped(times, vec![click("#a")]).check().unwrap_err();
        assert!(err.contains("a loop runs 1 to 50 turns"), "{err}");
    }
    let empty = looped(2, Vec::new()).check().unwrap_err();
    assert_eq!(empty, "a loop runs one action or more");
    let nested = looped(2, vec![click("#a"), looped(2, vec![click("#b")])])
        .check()
        .unwrap_err();
    assert_eq!(nested, "action 1 of the loop: a loop does not nest");
    let bad = looped(2, vec![click(" ")]).check().unwrap_err();
    assert_eq!(bad, "action 0 of the loop: selector is empty");
}

#[test]
fn the_captures_written_say_which_are_in_a_loop() {
    let capture = |name: &str| Action::Capture { name: name.into() };
    let actions = [
        capture("first"),
        Action::Loop {
            times: 4,
            actions: vec![capture("page"), click("#next")],
        },
    ];
    assert_eq!(
        Action::captures(&actions),
        [
            WrittenCapture {
                name: "first",
                looped: None,
            },
            WrittenCapture {
                name: "page",
                looped: Some(4),
            },
        ]
    );
}

#[test]
fn a_judge_is_written_bare_and_is_no_verb() {
    let json = serde_json::json!({"type": "judge"});
    let judge: Action = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(judge, Action::Judge {});
    assert_eq!(serde_json::to_value(&judge).unwrap(), json);
    assert!(
        serde_json::from_value::<Action>(serde_json::json!({"type": "judge", "ms": 5})).is_err()
    );
    assert!(judge.check().is_ok());
    assert!(!judge.optional());
    assert_eq!(judge.describe(), "judge");
    assert_eq!(judge.verb(), None);
    let looped = Action::Loop {
        times: 3,
        actions: vec![click("#next"), Action::Judge {}],
    };
    assert!(looped.check().is_ok());
    assert_eq!(looped.describe(), "loop 3 times: click \"#next\", judge");
    assert_eq!(Verb::of(&[Action::Judge {}, looped]), [Verb::Click]);
}

#[test]
fn seeded_steps_never_wait_a_fixed_time() {
    for seeded in [Seeded::Program, Seeded::Site] {
        assert!(Action::check_seeded(&[], seeded).is_err());
        assert!(Action::check_seeded(&[click("#ok")], seeded).is_ok());
        let waits =
            Action::check_seeded(&[click("#ok"), Action::Wait { ms: 1 }], seeded).unwrap_err();
        assert!(waits.starts_with("step 1:"), "{waits}");
    }
}

#[test]
fn seeded_steps_take_no_snapshot() {
    let captures = Action::check_seeded(
        &[
            click("#ok"),
            Action::Capture {
                name: "page1".into(),
            },
        ],
        Seeded::Program,
    )
    .unwrap_err();
    assert!(
        captures.starts_with("step 1: a seeded step takes no snapshot"),
        "{captures}"
    );
}

#[test]
fn seeded_steps_are_well_formed() {
    let empty = Action::check_seeded(&[click("#ok"), click(" ")], Seeded::Site).unwrap_err();
    assert_eq!(empty, "step 1: selector is empty");
    let scroll =
        Action::check_seeded(&[Action::Scroll { screens: Some(0) }], Seeded::Site).unwrap_err();
    assert!(scroll.contains("at least one screen"), "{scroll}");
}

#[test]
fn site_actions_loop_and_judge_a_programs_steps_do_neither() {
    let looped = [Action::Loop {
        times: 2,
        actions: vec![click("#next"), Action::Judge {}],
    }];
    assert!(Action::check_seeded(&looped, Seeded::Site).is_ok());
    let loops = Action::check_seeded(&looped, Seeded::Program).unwrap_err();
    assert!(
        loops.starts_with("step 0: a program's step is no loop"),
        "{loops}"
    );
    let judged =
        Action::check_seeded(&[click("#agree"), Action::Judge {}], Seeded::Program).unwrap_err();
    assert!(
        judged.starts_with("step 1: a program's step is no judge"),
        "{judged}"
    );
}

#[test]
fn a_seeded_loops_actions_neither_wait_nor_capture() {
    let waits = Action::check_seeded(
        &[Action::Loop {
            times: 2,
            actions: vec![click("#next"), Action::Wait { ms: 1 }],
        }],
        Seeded::Site,
    )
    .unwrap_err();
    assert!(waits.contains("does not wait a fixed time"), "{waits}");
}
