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

fn looped(times: u32, actions: Vec<Action>) -> Action {
    Action::Loop { times, actions }
}

#[test]
fn a_loop_and_each_of_its_actions_count_as_written() {
    let body = vec![click("#a"); 9];
    // Five loops of nine: fifty.
    let fifty: Vec<Action> = (0..5).map(|_| looped(50, body.clone())).collect();
    assert!(check(&fifty, 30_000).is_ok());
    let more = [fifty.as_slice(), &[click("#b")]].concat();
    let err = check(&more, 30_000).unwrap_err();
    assert!(err.contains("at most 50 actions"), "{err}");
    assert!(err.contains("got 51"), "{err}");
    let nested = check(&[looped(2, vec![looped(2, vec![click("#a")])])], 30_000).unwrap_err();
    assert_eq!(
        nested,
        "action 0: action 0 of the loop: a loop does not nest"
    );
    let times = check(&[looped(51, vec![click("#a")])], 30_000).unwrap_err();
    assert!(
        times.starts_with("action 0: a loop runs 1 to 50 turns"),
        "{times}"
    );
}

#[test]
fn a_capture_in_a_loop_takes_a_snapshot_a_turn() {
    let capture = |name: &str| Action::Capture { name: name.into() };
    let pager = |times| looped(times, vec![capture("page"), click("#next")]);
    assert!(check(&[capture("first"), pager(9)], 30_000).is_ok());
    let many = check(&[capture("first"), pager(10)], 30_000).unwrap_err();
    assert!(many.contains("at most 10 captures"), "{many}");
    assert!(many.contains("got 11"), "{many}");
    // A name is written once, in a loop or out of one.
    let twice = check(&[capture("page"), pager(2)], 30_000).unwrap_err();
    assert_eq!(
        twice,
        "each capture's name is given once; given more than once: \"page\""
    );
}

#[test]
fn what_a_loop_waits_counts_once_a_turn() {
    let wait = |ms| Action::Wait { ms };
    assert!(check(&[looped(4, vec![wait(5_000)])], 30_000).is_ok());
    let all = check(&[looped(5, vec![wait(5_000)])], 60_000).unwrap_err();
    assert!(all.contains("the waits come to 25000 ms"), "{all}");
    let one = check(&[looped(2, vec![click("#a"), wait(15_001)])], 60_000).unwrap_err();
    assert_eq!(
        one,
        "action 0: action 1 of the loop: a wait is at most 15000 ms (got 15001)"
    );
    // A target waited for 5 s by default, ten turns: 50 s.
    let wait_for = Action::WaitFor {
        selector: "#list".into(),
        timeout_ms: None,
        optional: false,
    };
    let deadline = check(&[looped(10, vec![wait_for.clone()])], 30_000).unwrap_err();
    assert!(deadline.contains("actions wait 50000 ms"), "{deadline}");
    assert!(check(&[looped(10, vec![wait_for])], 50_001).is_ok());
}

#[test]
fn a_judge_counts_as_an_action_and_waits_nothing_fixed() {
    let judge = Action::Judge {};
    // Forty-nine clicks and a judge: fifty; one more is too many.
    let fifty = [vec![click("#a"); 49], vec![judge.clone()]].concat();
    assert!(check(&fifty, 30_000).is_ok());
    let more = [fifty.as_slice(), std::slice::from_ref(&judge)].concat();
    let err = check(&more, 30_000).unwrap_err();
    assert!(err.contains("got 51"), "{err}");
    // In a loop too, once as written.
    let pager = looped(50, vec![click("#next"), judge.clone()]);
    assert!(check(std::slice::from_ref(&pager), 1_000).is_ok());
    let err = check(&[pager, looped(1, vec![click("#a"); 47])], 30_000).unwrap_err();
    assert!(err.contains("got 51"), "{err}");
    // Its wait is the page's readiness and the step's deadline: nothing is summed for it.
    let waits = [
        Action::Wait { ms: 15_000 },
        judge.clone(),
        Action::Wait { ms: 5_000 },
    ];
    assert!(check(&waits, 20_001).is_ok());
}
