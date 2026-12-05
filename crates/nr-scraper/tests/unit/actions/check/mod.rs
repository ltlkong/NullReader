use super::*;

fn click(selector: &str) -> Action {
    Action::Click {
        selector: selector.into(),
        optional: false,
    }
}

#[test]
fn seeded_steps_never_wait_a_fixed_time() {
    assert!(seeded(&[]).is_err());
    assert!(seeded(&[click("#ok")]).is_ok());
    let waits = seeded(&[click("#ok"), Action::Wait { ms: 1 }]).unwrap_err();
    assert!(waits.starts_with("step 1:"), "{waits}");
}

#[test]
fn seeded_steps_take_no_snapshot() {
    let captures = seeded(&[
        click("#ok"),
        Action::Capture {
            name: "page1".into(),
        },
    ])
    .unwrap_err();
    assert!(
        captures.starts_with("step 1: a seeded step takes no snapshot"),
        "{captures}"
    );
}

#[test]
fn seeded_steps_are_well_formed() {
    let empty = seeded(&[click("#ok"), click(" ")]).unwrap_err();
    assert_eq!(empty, "step 1: selector is empty");
    let scroll = seeded(&[Action::Scroll { screens: Some(0) }]).unwrap_err();
    assert!(scroll.contains("at least one screen"), "{scroll}");
}
