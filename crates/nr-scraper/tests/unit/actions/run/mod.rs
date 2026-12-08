use nr_shared::model::Country;
use std::sync::Arc;
use std::time::Duration;

use nr_shared::model::{Action, Failure, FailureReason};
use tokio::time::Instant;

use super::{Own, Place, Ran, Runs, action};
use crate::actions::fake::{CountedActs, FakePage, FakeSight};
use crate::actions::page::{Acts, PageError};
use crate::actions::program::run as program;
use crate::actions::{Snapshot, Snapshots};

/// What the acts of a step's own actions are told to, when a test does not count them.
fn acts() -> Arc<dyn Acts> {
    Arc::new(CountedActs::default())
}

/// A request's `actions` run in order on `page`, seen through `sight`, as `Acting::request` runs
/// them.
async fn run_seen(
    page: &mut FakePage,
    sight: &mut FakeSight,
    actions: &[Action],
    deadline: Instant,
) -> Result<(), Failure> {
    let mut snapshots = Snapshots::new(usize::MAX, deadline);
    let acts = acts();
    for (index, one) in actions.iter().enumerate() {
        let own = Runs::Request(Own {
            snapshots: &mut snapshots,
            acts: &acts,
        });
        action(
            page,
            sight,
            Place::of(index),
            one,
            FailureReason::ActionMisfit,
            own,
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

/// The calls of `page` but the pointer's events, which carry a click's pace.
fn but_pointer(page: &FakePage) -> Vec<String> {
    page.calls()
        .into_iter()
        .filter(|c| !["move ", "down ", "up "].iter().any(|p| c.starts_with(p)))
        .collect()
}

/// The most a click's pace takes: its glide and its hold.
const CLICK_MOST: Duration = Duration::from_millis(45);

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
    // A click glides onto its target, presses and releases; the walk turns the wheel where the
    // pointer stands.
    let calls: Vec<String> = page
        .calls()
        .into_iter()
        .map(|c| {
            if c.starts_with("move ") && c != "move 10,20" {
                s("move")
            } else if c.starts_with("down ") || c.starts_with("up ") {
                c[..c.find(' ').unwrap()].to_string()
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
            "move",
            "move",
            "move",
            "down",
            "up",
            "wait_for #q",
            "click #q",
            "move",
            "move",
            "move",
            "down",
            "up",
            "type l",
            "type a",
            "type m",
            "type p",
            "press Enter",
            "move",
            "move",
            "move 10,20",
            "wait_for #q",
            "wait_for select",
            "select select=de-DE",
            // A screen of the wheel's notches at the pointer.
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

    // A target the page's own engine reads as no selector does not fit the page.
    let deadline = Instant::now() + Duration::from_secs(30);
    let unread = Action::Click {
        selector: s("div["),
        optional: false,
    };
    let err = run(&mut page, &[unread], deadline).await.unwrap_err();
    assert_eq!(err.reason, FailureReason::ActionMisfit);
    assert!(
        err.message.contains("is no selector the page reads"),
        "{}",
        err.message
    );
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
    program(
        &mut page,
        sight,
        &agree,
        Some(Country::from_static("US")),
        deadline,
    )
    .await
    .unwrap();
    // Its button is not on the page: the page is not as the program has it.
    let err = program(
        &mut FakePage::default(),
        sight,
        &agree,
        Some(Country::from_static("US")),
        deadline,
    )
    .await
    .unwrap_err();
    assert_eq!(err.reason, FailureReason::SiteActionMisfit);
    // The tool failing is the engine's.
    let mut page = FakePage {
        fails: Some(PageError::Tool("the connection closed".into())),
        ..FakePage::default()
    };
    let err = program(
        &mut page,
        sight,
        &agree,
        Some(Country::from_static("US")),
        deadline,
    )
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
        Some(Country::from_static("DE")),
        deadline,
    )
    .await
    .unwrap();
    assert_eq!(market.calls(), ["wait_for select", "select select=de-DE"]);
    // A program's written value is its value.
    let err = program(
        &mut page(),
        sight,
        &[select("DE")],
        Some(Country::from_static("DE")),
        deadline,
    )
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
    assert_eq!(but_pointer(&page), ["wait_for #late", "click #late"]);
    let took = started.elapsed() - Duration::from_secs(1);
    assert!(took <= CLICK_MOST, "acted on as it came: {took:?}");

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
    assert_eq!(but_pointer(&page), ["wait_for #go", "click #go"]);
    let took = started.elapsed() - Duration::from_millis(300);
    assert!(
        took <= CLICK_MOST,
        "passed over at rest, not at its timeout"
    );
    let mut page = FakePage::with(&["#go"]);
    program(
        &mut page,
        &mut FakeSight::resting_at(rest),
        &list,
        Some(Country::from_static("US")),
        deadline,
    )
    .await
    .unwrap();
    assert_eq!(but_pointer(&page), ["wait_for #go", "click #go"]);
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
            Place::of(0),
            &missing,
            whose,
            Runs::Request(Own {
                snapshots: &mut Snapshots::new(usize::MAX, deadline),
                acts: &acts(),
            }),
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
    let acts = acts();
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
            Place::of(index),
            one,
            FailureReason::ActionMisfit,
            Runs::Request(Own {
                snapshots: &mut snapshots,
                acts: &acts,
            }),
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
    // Read at once (the time is the click's pace), within the traffic the step was given.
    assert!(started.elapsed() <= CLICK_MOST);
    assert!(page.calls().contains(&s("snapshot within 4096")));
}

/// Each `click`, `type`, `press`, `select` and `move` of a step's own is an act, and each screen its
/// `scroll` turns the wheel down; a `wait`, a `wait_for` and a `capture` are none.
#[tokio::test(start_paused = true)]
async fn each_act_of_a_steps_own_actions_is_told_as_it_begins() {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut page = FakePage::high(1800.0);
    page.present
        .lock()
        .unwrap()
        .extend(["#go", "#q", "select"].map(s));
    page.options = vec![(s("de-DE"), s("Deutschland"), s(""))];
    let sight = &mut FakeSight::resting_at(Instant::now());
    let mut snapshots = Snapshots::new(usize::MAX, deadline);
    let counted = Arc::new(CountedActs::default());
    let acts: Arc<dyn Acts> = counted.clone();
    let click = Action::Click {
        selector: s("#go"),
        optional: false,
    };
    for (one, after) in [
        (Action::Wait { ms: 10 }, 0),
        (
            Action::WaitFor {
                selector: s("#go"),
                timeout_ms: None,
                optional: false,
            },
            0,
        ),
        (Action::Capture { name: s("page") }, 0),
        (click, 1),
        (
            Action::Type {
                selector: s("#q"),
                text: s("ab"),
                optional: false,
            },
            2,
        ),
        (Action::Press { key: s("Enter") }, 3),
        (
            Action::Select {
                selector: s("select"),
                value: s("de-DE"),
                optional: false,
            },
            4,
        ),
        (Action::Move { x: 1.0, y: 2.0 }, 5),
        // A page three screens high: two screens down.
        (Action::Scroll { screens: None }, 7),
    ] {
        let own = Runs::Request(Own {
            snapshots: &mut snapshots,
            acts: &acts,
        });
        let at = Place::of(0);
        let misfit = FailureReason::ActionMisfit;
        action(&mut page, sight, at, &one, misfit, own, deadline)
            .await
            .unwrap();
        assert_eq!(counted.began(), after, "{one:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_program_takes_no_snapshot() {
    let deadline = Instant::now() + Duration::from_secs(30);
    let err = program(
        &mut FakePage::default(),
        &mut FakeSight::default(),
        &[Action::Capture { name: s("page1") }],
        Some(Country::from_static("US")),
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

/// In a loop, an action whose target the page lacks ends its loop; one that does not fit the page
/// otherwise fails as out of a loop, and an optional one is passed over.
#[tokio::test(start_paused = true)]
async fn a_loops_action_whose_target_is_missing_ends_its_loop() {
    let deadline = Instant::now() + Duration::from_secs(30);
    let in_loop = Place::looped(2, 1, 3);
    let run_at = |at, one: Action| async move {
        action(
            &mut FakePage::with(&["select"]),
            &mut FakeSight::resting_at(Instant::now()),
            at,
            &one,
            FailureReason::ActionMisfit,
            Runs::Request(Own {
                snapshots: &mut Snapshots::new(usize::MAX, deadline),
                acts: &acts(),
            }),
            deadline,
        )
        .await
    };
    let click = |optional| Action::Click {
        selector: s("#next"),
        optional,
    };
    let Ok(Ran::Lacked(why)) = run_at(in_loop, click(false)).await else {
        panic!("a missing target ends the loop");
    };
    assert!(why.starts_with("no element matches \"#next\""), "{why}");
    assert_eq!(run_at(in_loop, click(true)).await.unwrap(), Ran::Done);
    let out = run_at(Place::of(2), click(false)).await.unwrap_err();
    assert_eq!(out.reason, FailureReason::ActionMisfit);
    // The select is there, its option is not: no missing target.
    let select = Action::Select {
        selector: s("select"),
        value: s("de-DE"),
        optional: false,
    };
    let misfit = run_at(in_loop, select).await.unwrap_err();
    assert!(
        misfit.message.starts_with("action #2.1 (turn 3) select"),
        "{}",
        misfit.message
    );
}
