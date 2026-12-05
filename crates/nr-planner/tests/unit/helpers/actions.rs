use super::*;

fn click(selector: &str) -> Action {
    Action::Click {
        selector: selector.into(),
        optional: false,
    }
}

#[test]
fn a_request_is_bounded_and_its_waits_most_of_all() {
    let many = vec![Action::Scroll { screens: None }; MAX_ACTIONS + 1];
    assert!(
        check(&many, 30_000)
            .unwrap_err()
            .contains(&format!("at most {MAX_ACTIONS}"))
    );
    assert!(check(&many[1..], 30_000).is_ok());
    assert_eq!(
        check(&[click("#a"), click(" ")], 30_000).unwrap_err(),
        "action 1: selector is empty"
    );
    let wait = |ms| Action::Wait { ms };
    assert!(check(&[wait(15_000)], 30_000).is_ok());
    let one = check(&[wait(15_001)], 30_000).unwrap_err();
    assert!(one.contains("at most 15000"), "{one}");
    let all = check(&[wait(10_000), wait(10_001)], 60_000).unwrap_err();
    assert!(all.contains("at most 20000 ms in all"), "{all}");
    let deadline = check(&[wait(5_000)], 5_000).unwrap_err();
    assert!(
        deadline.contains("does not fit the 5000 ms a scrape is given"),
        "{deadline}"
    );
    let visit = Action::Visit {
        url: "/relative".into(),
    };
    assert!(check(&[visit], 30_000).unwrap_err().contains("absolute"));
}

#[test]
fn a_wait_for_waits_its_timeout_or_the_default() {
    let wait_for = |timeout_ms| Action::WaitFor {
        selector: "#list".into(),
        timeout_ms,
        optional: false,
    };
    assert!(check(&[wait_for(Some(2_000))], 5_000).is_ok());
    let default = check(&[wait_for(None)], 5_000).unwrap_err();
    assert!(default.contains("actions wait 5000 ms"), "{default}");
    assert!(check(&[wait_for(None)], 5_001).is_ok());
}

#[test]
fn a_scroll_goes_one_screen_at_least_and_as_many_as_asked() {
    let scroll = |screens| Action::Scroll { screens };
    assert!(check(&[scroll(None)], 30_000).is_ok());
    assert!(check(&[scroll(Some(40))], 30_000).is_ok());
    let none = check(&[scroll(Some(0))], 30_000).unwrap_err();
    assert!(none.contains("at least one screen"), "{none}");
}

#[test]
fn a_request_takes_ten_captures_at_most_each_name_once() {
    let capture = |name: &str| Action::Capture { name: name.into() };
    let ten: Vec<Action> = (0..MAX_CAPTURES)
        .map(|i| capture(&format!("page{i}")))
        .collect();
    assert!(check(&ten, 30_000).is_ok());
    let eleven: Vec<Action> = (0..=MAX_CAPTURES)
        .map(|i| capture(&format!("page{i}")))
        .collect();
    let many = check(&eleven, 30_000).unwrap_err();
    assert!(many.contains("at most 10 captures"), "{many}");
    let twice = check(
        &[capture("a"), click("#next"), capture("b"), capture("a")],
        30_000,
    )
    .unwrap_err();
    assert_eq!(
        twice,
        "each capture's name is given once; given more than once: \"a\""
    );
    let empty = check(&[capture(" ")], 30_000).unwrap_err();
    assert_eq!(empty, "action 0: name is empty");
}
