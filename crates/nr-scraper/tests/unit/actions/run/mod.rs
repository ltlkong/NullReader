use std::time::Duration;

use nr_shared::model::{Action, Failure, FailureReason};
use tokio::time::Instant;

use super::{action, program};
use crate::actions::capture::{Snapshot, Snapshots};
use crate::actions::fake::{FakePage, FakeSight};
use crate::actions::page::PageError;

/// A request's `actions` run in order on `page`, seen through `sight`, as `Acting::request` runs
/// them.
async fn run_seen(
    page: &mut FakePage,
    sight: &mut FakeSight,
    actions: &[Action],
    deadline: Instant,
) -> Result<(), Failure> {
    let mut snapshots = Snapshots::new(usize::MAX, deadline);
    for (index, one) in actions.iter().enumerate() {
        action(
            page,
            sight,
            index,
            one,
            FailureReason::ActionMisfit,
            &mut snapshots,
            deadline,
        )
        .await?;
    }
    Ok(())
}

/// The same on a page that stays active.
async fn run(page: &mut FakePage, actions: &[Action], deadline: Instant) -> Result<(), Failure> {
    run_seen(page, &mut FakeSight::default(), actions, deadline).await
}

fn s(text: &str) -> String {
    text.to_string()
}

#[tokio::test(start_paused = true)]
async fn each_verb_is_the_adaptors_operations() {
    let mut page = FakePage::high(1800.0);
    page.present
        .lock()
        .unwrap()
        .extend(["#go", "#q", "select"].map(s));
    page.options = vec![
        (s(""), s("Pick one"), s("")),
        (s("de-DE"), s("Deutschland"), s("")),
    ];
    let actions = vec![
        Action::Click {
            selector: s("#go"),
            optional: false,
        },
        Action::Type {
            selector: s("#q"),
            text: s("lamp"),
            optional: false,
        },
        Action::Press { key: s("Enter") },
        Action::Move { x: 10.0, y: 20.0 },
        Action::WaitFor {
            selector: s("#q"),
            timeout_ms: None,
            optional: false,
        },
        Action::Select {
            selector: s("select"),
            value: s("de-DE"),
            optional: false,
        },
        Action::Scroll { screens: Some(1) },
        Action::Reload {},
        Action::Visit {
            url: s("https://a.example/next"),
        },
    ];
    let deadline = Instant::now() + Duration::from_secs(30);
    run(&mut page, &actions, deadline).await.unwrap();
    // The pointer is brought onto the page somewhere in its middle.
    let calls: Vec<String> = page
        .calls()
        .into_iter()
        .map(|c| {
            if c.starts_with("move ") && c != "move 10,20" {
                s("move onto the page")
            } else {
                c
            }
        })
        .collect();
    // Each target is waited for first.
    assert_eq!(
        calls,
        [
            "wait_for #go",
            "click #go",
            "wait_for #q",
            "click #q",
            "type lamp",
            "press Enter",
            "move 10,20",
            "wait_for #q",
            "wait_for select",
            "select select=de-DE",
            // A screen of the wheel's notches at the pointer.
            "move onto the page",
            "wheel by 0,120",
            "wheel by 0,120",
            "wheel by 0,120",
            "wheel by 0,120",
            "wheel by 0,120",
            "reload",
            "visit https://a.example/next",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_wait_waits_what_was_asked_and_wait_for_until_the_element_comes() {
    let started = Instant::now();
    let mut page = FakePage {
        appears: [(s("#late"), started + Duration::from_secs(3))].into(),
        ..FakePage::default()
    };
    let deadline = started + Duration::from_secs(30);
    run(&mut page, &[Action::Wait { ms: 1500 }], deadline)
        .await
        .unwrap();
    assert_eq!(started.elapsed(), Duration::from_millis(1500));
    let late = Action::WaitFor {
        selector: s("#late"),
        timeout_ms: None,
        optional: false,
    };
    run(&mut page, &[late], deadline).await.unwrap();
    assert_eq!(
        started.elapsed(),
        Duration::from_secs(3),
        "woken when it came"
    );
}

#[tokio::test(start_paused = true)]
async fn a_failure_names_the_action_and_whose_it_is() {
    let mut page = FakePage::default();
    let deadline = Instant::now() + Duration::from_secs(30);
    let missing = Action::Click {
        selector: s("#no"),
        optional: false,
    };
    let err = run(&mut page, &[Action::Reload {}, missing], deadline)
        .await
        .unwrap_err();
    assert_eq!(err.reason, FailureReason::ActionMisfit);
    assert!(
        err.message.starts_with("action #1 click \"#no\" failed"),
        "{}",
        err.message
    );

    // An element that does not come within its timeout, on a page that stays active, is the
    // request's.
    let short = Action::WaitFor {
        selector: s("#never"),
        timeout_ms: Some(1000),
        optional: false,
    };
    let err = run(&mut page, &[short], deadline).await.unwrap_err();
    assert_eq!(err.reason, FailureReason::ActionMisfit);
    let long = Action::WaitFor {
        selector: s("#never"),
        timeout_ms: Some(60_000),
        optional: false,
    };
    let err = run(&mut page, &[long], deadline).await.unwrap_err();
    assert_eq!(err.reason, FailureReason::Timeout);
    assert_eq!(Instant::now(), deadline);
}

#[tokio::test(start_paused = true)]
async fn a_program_the_page_went_on_under_is_done_and_one_that_does_not_fit_is_the_sites() {
    let deadline = Instant::now() + Duration::from_secs(30);
    let agree = [Action::Click {
        selector: s("#agree"),
        optional: false,
    }];
    let sight = &mut FakeSight::default();
    // Its click led the page to another document.
    let mut page = FakePage {
        fails: Some(PageError::Moved("the document went".into())),
        ..FakePage::default()
    };
    program(&mut page, sight, &agree, "US", deadline)
        .await
        .unwrap();
    // Its button is not on the page: the page is not as the program has it.
    let err = program(&mut FakePage::default(), sight, &agree, "US", deadline)
        .await
        .unwrap_err();
    assert_eq!(err.reason, FailureReason::SiteActionMisfit);
    // The tool failing is the engine's.
    let mut page = FakePage {
        fails: Some(PageError::Tool("the connection closed".into())),
        ..FakePage::default()
    };
    let err = program(&mut page, sight, &agree, "US", deadline)
        .await
        .unwrap_err();
    assert_eq!(err.reason, FailureReason::Engine);
    assert!(
        err.message.contains("the connection closed"),
        "{}",
        err.message
    );
}

#[tokio::test(start_paused = true)]
async fn a_requests_action_the_page_went_on_under_is_the_sites_failure() {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut page = FakePage {
        fails: Some(PageError::Moved("the document went".into())),
        ..FakePage::default()
    };
    let go = Action::Click {
        selector: s("#go"),
        optional: false,
    };
    let err = run(&mut page, &[go], deadline).await.unwrap_err();
    assert_eq!(err.reason, FailureReason::PageMoved);
    assert!(err.message.contains("another document"), "{}", err.message);
}

#[tokio::test(start_paused = true)]
async fn a_select_takes_the_option_of_its_value_and_a_programs_of_the_country_the_countrys() {
    let deadline = Instant::now() + Duration::from_secs(30);
    let page = || {
        let mut page = FakePage::with(&["select"]);
        page.options = vec![
            (s(""), s("Pick one"), s("")),
            (s("de-DE"), s("Deutschland"), s("")),
        ];
        page
    };
    let select = |value: &str| Action::Select {
        selector: s("select"),
        value: s(value),
        optional: false,
    };
    // A request's own: the option whose value is its value, no other.
    let mut exact = page();
    run(&mut exact, &[select("de-DE")], deadline).await.unwrap();
    assert_eq!(exact.calls(), ["wait_for select", "select select=de-DE"]);
    for value in ["DE", "deutschland", " de-DE"] {
        let err = run(&mut page(), &[select(value)], deadline)
            .await
            .unwrap_err();
        assert_eq!(err.reason, FailureReason::ActionMisfit, "{value}");
    }
    // A program's of the country: the option for the country the step is for.
    let sight = &mut FakeSight::default();
    let mut market = page();
    program(
        &mut market,
        sight,
        &[select(crate::actions::program::COUNTRY)],
        "DE",
        deadline,
    )
    .await
    .unwrap();
    assert_eq!(market.calls(), ["wait_for select", "select select=de-DE"]);
    // A program's written value is its value.
    let err = program(&mut page(), sight, &[select("DE")], "DE", deadline)
        .await
        .unwrap_err();
    assert_eq!(err.reason, FailureReason::SiteActionMisfit);
}

#[tokio::test(start_paused = true)]
async fn a_target_is_waited_for_while_the_page_is_active() {
    let started = Instant::now();
    let deadline = started + Duration::from_secs(30);
    let click = Action::Click {
        selector: s("#late"),
        optional: false,
    };
    // It comes before the page is at rest: acted on as it comes.
    let mut page = FakePage {
        appears: [(s("#late"), started + Duration::from_secs(1))].into(),
        ..FakePage::default()
    };
    let mut sight = FakeSight::resting_at(started + Duration::from_secs(3));
    run_seen(
        &mut page,
        &mut sight,
        std::slice::from_ref(&click),
        deadline,
    )
    .await
    .unwrap();
    assert_eq!(page.calls(), ["wait_for #late", "click #late"]);
    assert_eq!(started.elapsed(), Duration::from_secs(1));

    // The page comes to rest without it: it did not come, then and there.
    let started = Instant::now();
    let mut sight = FakeSight::resting_at(started + Duration::from_millis(300));
    let clicks = std::slice::from_ref(&click);
    let err = run_seen(&mut FakePage::default(), &mut sight, clicks, deadline)
        .await
        .unwrap_err();
    assert_eq!(err.reason, FailureReason::ActionMisfit);
    assert!(
        err.message.ends_with("the page came to rest without it"),
        "{}",
        err.message
    );
    assert_eq!(started.elapsed(), Duration::from_millis(300));
    assert_eq!(sight.rests, 1);

    // A page that stays active: a `wait_for`'s own timeout bounds the wait; a click uses the
    // default 5 s.
    let started = Instant::now();
    let wait_for = Action::WaitFor {
        selector: s("#late"),
        timeout_ms: Some(2_000),
        optional: false,
    };
    let err = run(&mut FakePage::default(), &[wait_for], deadline)
        .await
        .unwrap_err();
    assert!(
        err.message
            .ends_with("the page was active 2000 ms without it"),
        "{}",
        err.message
    );
    assert_eq!(started.elapsed(), Duration::from_secs(2));
    let started = Instant::now();
    run(&mut FakePage::default(), &[click], deadline)
        .await
        .unwrap_err();
    assert_eq!(started.elapsed(), super::PAGE_ACTIVE_LIMIT);
}

#[tokio::test(start_paused = true)]
async fn an_optional_action_the_page_lacks_the_target_of_is_passed_over() {
    let started = Instant::now();
    let deadline = started + Duration::from_secs(30);
    let click = |selector: &str| Action::Click {
        selector: s(selector),
        optional: true,
    };
    let wait_for = |timeout_ms| Action::WaitFor {
        selector: s("#never"),
        timeout_ms: Some(timeout_ms),
        optional: true,
    };
    // Without its element, once the page is at rest, the next one runs, in a request's list and a
    // program alike.
    let list = [click("#no"), wait_for(5_000), click("#go")];
    let rest = started + Duration::from_millis(300);
    let mut page = FakePage::with(&["#go"]);
    run_seen(&mut page, &mut FakeSight::resting_at(rest), &list, deadline)
        .await
        .unwrap();
    assert_eq!(page.calls(), ["wait_for #go", "click #go"]);
    assert_eq!(
        started.elapsed(),
        Duration::from_millis(300),
        "passed over at rest, not at its timeout"
    );
    let mut page = FakePage::with(&["#go"]);
    program(
        &mut page,
        &mut FakeSight::resting_at(rest),
        &list,
        "US",
        deadline,
    )
    .await
    .unwrap();
    assert_eq!(page.calls(), ["wait_for #go", "click #go"]);
    // On a page that stays active, at its timeout.
    let started = Instant::now();
    let mut page = FakePage::default();
    run(&mut page, &[wait_for(2_000)], deadline).await.unwrap();
    assert_eq!(started.elapsed(), Duration::from_secs(2));
    // The step's time running out during it, or the tool failing, is no target lacking.
    let err = run(&mut FakePage::default(), &[wait_for(60_000)], deadline)
        .await
        .unwrap_err();
    assert_eq!(err.reason, FailureReason::Timeout);
    let mut page = FakePage {
        fails: Some(PageError::Tool("the connection closed".into())),
        ..FakePage::default()
    };
    let rest = Instant::now();
    let deadline = rest + Duration::from_secs(30);
    let err = run_seen(
        &mut page,
        &mut FakeSight::resting_at(rest),
        &[click("#go")],
        deadline,
    )
    .await
    .unwrap_err();
    assert_eq!(err.reason, FailureReason::Engine);
}

#[tokio::test(start_paused = true)]
async fn an_action_that_does_not_fit_the_page_is_whose_the_list_is() {
    let deadline = Instant::now() + Duration::from_secs(30);
    let missing = Action::Click {
        selector: s("#no"),
        optional: false,
    };
    let sight = &mut FakeSight::resting_at(Instant::now());
    for whose in [FailureReason::ActionMisfit, FailureReason::SiteActionMisfit] {
        let err = action(
            &mut FakePage::default(),
            sight,
            0,
            &missing,
            whose,
            &mut Snapshots::new(usize::MAX, deadline),
            deadline,
        )
        .await
        .unwrap_err();
        assert_eq!(err.reason, whose);
    }
}

/// A capture reads the page as it stands, at once, under its name, in the order taken.
#[tokio::test(start_paused = true)]
async fn a_capture_keeps_the_page_as_it_stands() {
    let started = Instant::now();
    let deadline = started + Duration::from_secs(30);
    let mut page = FakePage::with(&["#first"]);
    let sight = &mut FakeSight::resting_at(started);
    let mut snapshots = Snapshots::new(4096, deadline);
    let capture = |name: &str| Action::Capture { name: s(name) };
    let actions = [
        capture("page1"),
        Action::Click {
            selector: s("#first"),
            optional: false,
        },
        capture("page2"),
    ];
    for (index, one) in actions.iter().enumerate() {
        action(
            &mut page,
            sight,
            index,
            one,
            FailureReason::ActionMisfit,
            &mut snapshots,
            deadline,
        )
        .await
        .unwrap();
        if index == 0 {
            page.present.lock().unwrap().insert(s("#second"));
        }
    }
    assert_eq!(
        snapshots.into_taken(),
        [
            Snapshot {
                name: s("page1"),
                html: "<body><p>#first</p></body>".into(),
            },
            Snapshot {
                name: s("page2"),
                html: "<body><p>#first</p><p>#second</p></body>".into(),
            },
        ]
    );
    // Read at once, within the traffic the step was given.
    assert_eq!(started.elapsed(), Duration::ZERO);
    assert!(page.calls().contains(&s("snapshot within 4096")));
}

#[tokio::test(start_paused = true)]
async fn a_program_takes_no_snapshot() {
    let deadline = Instant::now() + Duration::from_secs(30);
    let err = program(
        &mut FakePage::default(),
        &mut FakeSight::default(),
        &[Action::Capture { name: s("page1") }],
        "US",
        deadline,
    )
    .await
    .unwrap_err();
    assert!(
        err.message.contains("a program takes no snapshot"),
        "{}",
        err.message
    );
}
