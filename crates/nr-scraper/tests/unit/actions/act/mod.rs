#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use nr_shared::model::{Failure, FailureReason, Verb};
use tokio::time::Instant;

use super::*;
use crate::actions::fake::{FakePage, FakeSight};
use crate::actions::program::{Program, Set};
use crate::actions::solve::{Given, Outside, Solver};
use crate::interfaces::helpers::Exit;

fn programs(yaml: &str) -> Programs {
    let listed: Vec<Program> = serde_saphyr::from_str(yaml).unwrap();
    Programs::new(Set::new(listed).unwrap())
}

const CONSENT: &str = "
- id: other-platform
  on: { check: consent, present: '#other' }
  steps: [{ type: click, selector: '#other button' }]
- id: platform
  on: { check: consent, present: '#banner' }
  steps:
    - { type: wait_for, selector: '#agree' }
    - { type: click, selector: '#agree' }
- id: market
  on: { check: choose-market, present: select }
  steps: [{ type: select, selector: select, value: '{country}' }]
";

fn seen(check: &str) -> Seen<'_> {
    Seen {
        check: Some(check),
        url: "https://a.example/",
        ..Seen::default()
    }
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

#[tokio::test(start_paused = true)]
async fn the_program_whose_element_the_page_has_runs_once() {
    let acting = Acting::new(programs(CONSENT), Solvers::none());
    let mut page = FakePage::with(&["#banner", "#agree"]);
    let mut done = Done::default();
    let act = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("consent"),
            &Verb::ALL,
            "US",
            &mut done,
            deadline(),
            None,
        )
        .await;
    assert!(
        matches!(&act, Act::Program { id, outcome: Ok(()) } if id == "platform"),
        "{act:?}"
    );
    // Its click waits for its target too.
    assert_eq!(
        page.calls(),
        ["wait_for #agree", "wait_for #agree", "click #agree"]
    );
    // Judged again and still a wall: the program does not run twice.
    let again = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("consent"),
            &Verb::ALL,
            "US",
            &mut done,
            deadline(),
            None,
        )
        .await;
    assert!(matches!(again, Act::Nothing), "{again:?}");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_done_about_what_no_program_is_on_or_cannot_be_run() {
    let acting = Acting::new(programs(CONSENT), Solvers::none());
    let mut page = FakePage::with(&["#banner", "select"]);
    let mut done = Done::default();
    for (seen, can) in [
        (seen("captcha"), &Verb::ALL[..]),
        // A page that cannot click.
        (seen("consent"), &[Verb::WaitFor, Verb::Select][..]),
        // A page that cannot select.
        (seen("choose-market"), &[Verb::Click][..]),
        (Seen::default(), &Verb::ALL[..]),
    ] {
        let act = acting
            .on(
                &mut page,
                &mut FakeSight::default(),
                seen,
                can,
                "DE",
                &mut done,
                deadline(),
                None,
            )
            .await;
        assert!(matches!(act, Act::Nothing), "{act:?}");
    }
    assert!(page.calls().is_empty());
    let act = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("choose-market"),
            &Verb::ALL,
            "DE",
            &mut done,
            deadline(),
            None,
        )
        .await;
    assert!(matches!(act, Act::Program { .. }), "{act:?}");
}

/// Counts its runs; finishes some time after it was asked, as a unit waiting on another service
/// would.
struct Unit(Arc<AtomicUsize>);

#[async_trait]
impl Solver for Unit {
    async fn solve(
        &self,
        page: &mut dyn Page,
        check: &str,
        _: Option<&str>,
        _: Given<'_>,
        _: Instant,
    ) -> Result<(), Failure> {
        tokio::time::sleep(Duration::from_secs(2)).await;
        self.0.fetch_add(1, Ordering::SeqCst);
        page.press(check)
            .await
            .map_err(|e| Failure::new(nr_shared::model::FailureReason::Engine, e.to_string()))
    }
}

#[tokio::test(start_paused = true)]
async fn a_check_no_program_passes_goes_to_its_kinds_unit_once() {
    let runs = Arc::new(AtomicUsize::new(0));
    let acting = Acting::new(
        programs(CONSENT),
        Solvers::none().with(&["captcha"], Unit(runs.clone())),
    );
    let mut page = FakePage::default();
    let mut done = Done::default();
    let started = Instant::now();
    let act = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("captcha"),
            &Verb::ALL,
            "US",
            &mut done,
            deadline(),
            None,
        )
        .await;
    assert!(
        matches!(&act, Act::Solver { check, outside: false, outcome: Ok(()) } if check == "captcha"),
        "{act:?}"
    );
    assert_eq!(
        started.elapsed(),
        Duration::from_secs(2),
        "finished when it did"
    );
    let again = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("captcha"),
            &Verb::ALL,
            "US",
            &mut done,
            deadline(),
            None,
        )
        .await;
    assert!(matches!(again, Act::Nothing));
    assert_eq!(runs.load(Ordering::SeqCst), 1);
    // A consent wall with no platform's element: no unit is for it.
    let act = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("consent"),
            &Verb::ALL,
            "US",
            &mut done,
            deadline(),
            None,
        )
        .await;
    assert!(matches!(act, Act::Nothing));
}

/// Presses its name when it acts.
struct Named(&'static str);

#[async_trait]
impl Solver for Named {
    async fn solve(
        &self,
        page: &mut dyn Page,
        _: &str,
        _: Option<&str>,
        _: Given<'_>,
        _: Instant,
    ) -> Result<(), Failure> {
        page.press(self.0).await.unwrap();
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_kinds_units_act_in_turn_each_once_a_step() {
    let acting = Acting::new(
        Programs::default(),
        Solvers::none()
            .with(&["one-button"], Named("press"))
            .with(&["captcha", "one-button"], Named("again")),
    );
    let mut page = FakePage::default();
    let mut done = Done::default();
    let mut act_on = async |check| {
        acting
            .on(
                &mut page,
                &mut FakeSight::default(),
                seen(check),
                &Verb::ALL,
                "US",
                &mut done,
                deadline(),
                None,
            )
            .await
    };
    for _ in 0..3 {
        act_on("one-button").await;
    }
    // The unit for both kinds acted on the first already.
    assert!(matches!(act_on("captcha").await, Act::Nothing));
    assert_eq!(page.calls(), ["press press", "press again"]);
    assert!(done.answered("one-button") && !done.answered("captcha"));
}

/// What a [`Notes`] unit was given: each deadline, with the server of the exit beside it.
type Noted = Arc<Mutex<Vec<(Instant, Option<String>)>>>;

/// Notes the deadline and the exit it was given; asks an outside service when `asks`.
struct Notes {
    asks: bool,
    got: Noted,
}

#[async_trait]
impl Solver for Notes {
    async fn solve(
        &self,
        _: &mut dyn Page,
        _: &str,
        _: Option<&str>,
        given: Given<'_>,
        deadline: Instant,
    ) -> Result<(), Failure> {
        self.got
            .lock()
            .unwrap()
            .push((deadline, given.exit.map(Exit::server)));
        Ok(())
    }
    fn asks_outside(&self) -> bool {
        self.asks
    }
}

fn exit() -> Exit {
    Exit {
        scheme: "http".into(),
        host: "exit.example".into(),
        port: 3128,
        username: Some("u".into()),
        password: Some("p".into()),
    }
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_asks_a_service_acts_only_on_a_step_that_may_ask() {
    let asking = Arc::new(Mutex::new(Vec::new()));
    let other = Arc::new(Mutex::new(Vec::new()));
    let acting = Acting::new(
        Programs::default(),
        Solvers::none()
            .with(
                &["slider"],
                Notes {
                    asks: true,
                    got: asking.clone(),
                },
            )
            .with(
                &["slider"],
                Notes {
                    asks: false,
                    got: other.clone(),
                },
            ),
    );
    let page_time = deadline();
    let step = Instant::now() + Duration::from_secs(90);
    let exit = exit();
    // A step that may not ask: the unit that asks is passed over, every time.
    let mut done = Done::default();
    for _ in 0..2 {
        acting
            .on(
                &mut FakePage::default(),
                &mut FakeSight::default(),
                seen("slider"),
                &Verb::ALL,
                "US",
                &mut done,
                page_time,
                None,
            )
            .await;
    }
    assert!(!acting.solves("slider", &done, false));
    assert!(asking.lock().unwrap().is_empty(), "never given");
    assert_eq!(*other.lock().unwrap(), [(page_time, None)]);
    // A step that may ask: it acts in its turn, by the step's deadline and given its exit.
    let mut done = Done::default();
    let outside = Some(Outside {
        deadline: step,
        exit: Some(&exit),
    });
    assert!(acting.solves("slider", &done, true));
    for asks in [true, false] {
        let act = acting
            .on(
                &mut FakePage::default(),
                &mut FakeSight::default(),
                seen("slider"),
                &Verb::ALL,
                "US",
                &mut done,
                page_time,
                outside,
            )
            .await;
        assert!(
            matches!(&act, Act::Solver { outside, outcome: Ok(()), .. } if *outside == asks),
            "{act:?}"
        );
    }
    assert_eq!(
        *asking.lock().unwrap(),
        [(step, Some("http://exit.example:3128".to_string()))]
    );
    assert_eq!(
        *other.lock().unwrap(),
        [(page_time, None), (page_time, None)]
    );
}

/// Holds what the page does from its document's start (`HELD`), and lets it go when asked.
struct Holds;

const HELD: &str = "/* held */";

#[async_trait]
impl Solver for Holds {
    async fn solve(
        &self,
        _: &mut dyn Page,
        _: &str,
        _: Option<&str>,
        _: Given<'_>,
        _: Instant,
    ) -> Result<(), Failure> {
        Ok(())
    }
    fn document_script(&self) -> Option<&'static str> {
        Some(HELD)
    }
    async fn let_go(&self, page: &dyn Page) -> bool {
        page.read(HELD).await.unwrap() == serde_json::json!(true)
    }
}

/// A page that holds something for the unit.
fn holding() -> FakePage {
    FakePage {
        answers: vec![(HELD, serde_json::json!(true))],
        ..FakePage::default()
    }
}

#[tokio::test(start_paused = true)]
async fn what_units_hold_goes_but_for_the_unit_still_to_act_on_the_check_shown() {
    let solvers = Solvers::none()
        .with(&["submits-itself"], Holds)
        .with(&["captcha"], Named("again"));
    assert_eq!(solvers.document_scripts().collect::<Vec<_>>(), [HELD]);
    let acting = Acting::new(Programs::default(), solvers);
    let mut page = holding();
    let mut done = Done::default();
    assert!(!acting.let_go(&page, Some("submits-itself"), &done).await);
    assert!(page.calls().is_empty(), "kept for the unit about to act");
    // Judged anything else, the page goes on with what was held.
    assert!(acting.let_go(&page, Some("captcha"), &done).await);
    assert!(acting.let_go(&page, None, &done).await);
    // Once the unit acted, what it holds goes whatever the page shows.
    acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("submits-itself"),
            &Verb::ALL,
            "US",
            &mut done,
            deadline(),
            None,
        )
        .await;
    assert!(acting.let_go(&page, Some("submits-itself"), &done).await);
    assert_eq!(page.calls(), vec![format!("read {HELD}"); 3]);
}

#[tokio::test(start_paused = true)]
async fn a_requests_actions_let_go_what_each_made() {
    let acting = Acting::new(
        Programs::default(),
        Solvers::none().with(&["captcha"], Holds),
    );
    let mut page = holding();
    let s = |text: &str| text.to_string();
    let actions = [
        Action::Press { key: s("Enter") },
        // A scroll and a move another follows press and type nothing.
        Action::Scroll { screens: Some(1) },
        Action::Move { x: 1.0, y: 2.0 },
        Action::Press { key: s("Tab") },
        Action::Move { x: 3.0, y: 4.0 },
    ];
    acting
        .request(
            &mut page,
            &mut FakeSight::default(),
            &actions,
            None,
            &mut Snapshots::new(usize::MAX, deadline()),
            deadline(),
        )
        .await
        .unwrap();
    let held = format!("read {HELD}");
    let calls: Vec<String> = page
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("press") || c.starts_with("move") || *c == held)
        .collect();
    assert_eq!(
        calls,
        [
            "press Enter",
            &held,
            "move 1,2",
            "press Tab",
            &held,
            "move 3,4",
            &held
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn actions_that_do_not_fit_the_page_are_the_requests_or_the_sites() {
    let acting = Acting::new(Programs::default(), Solvers::none());
    let actions = [Action::Click {
        selector: "#transcript".into(),
        optional: false,
    }];
    let own = acting
        .request(
            &mut FakePage::default(),
            &mut FakeSight::default(),
            &actions,
            None,
            &mut Snapshots::new(usize::MAX, deadline()),
            deadline(),
        )
        .await
        .unwrap_err();
    assert_eq!(own.reason, FailureReason::ActionMisfit);
    assert!(
        own.message.starts_with("action #0 click"),
        "{}",
        own.message
    );
    // Stored for the address: the page is not as they have it, and another route may meet it as
    // they do.
    let stored = acting
        .request(
            &mut FakePage::default(),
            &mut FakeSight::default(),
            &actions,
            Some("video-page"),
            &mut Snapshots::new(usize::MAX, deadline()),
            deadline(),
        )
        .await
        .unwrap_err();
    assert_eq!(stored.reason, FailureReason::SiteActionMisfit);
    assert!(
        stored
            .message
            .starts_with("the site actions video-page: action #0 click"),
        "{}",
        stored.message
    );
}

#[test]
fn what_acting_names_is_what_the_judge_declares() {
    let set = Set::new(serde_saphyr::from_str(CONSENT).unwrap()).unwrap();
    let solvers = Solvers::none().with(&["captcha"], Unit(Arc::default()));
    let declared = |names: &'static [&'static str]| move |n: &str| names.contains(&n);
    let checks = declared(&["consent", "choose-market", "captcha"]);
    check_names(&set, &solvers, checks, declared(&[])).unwrap();
    let e = check_names(
        &set,
        &solvers,
        declared(&["consent", "captcha"]),
        declared(&[]),
    )
    .unwrap_err();
    assert_eq!(
        e,
        "program \"market\" is on the kind of check \"choose-market\", which the judge's seed \
         does not declare"
    );
    let e = check_names(
        &set,
        &solvers,
        declared(&["consent", "choose-market"]),
        declared(&[]),
    )
    .unwrap_err();
    assert_eq!(
        e,
        "a solver unit for the kind of check \"captcha\": the judge's seed does not declare it"
    );
    let vendors: Vec<Program> = serde_saphyr::from_str(
        "- id: v\n  on: { vendor: w }\n  steps: [{ type: press, key: Enter }]\n",
    )
    .unwrap();
    let e = check_names(
        &Set::new(vendors).unwrap(),
        &Solvers::none(),
        checks,
        declared(&["x"]),
    )
    .unwrap_err();
    assert_eq!(
        e,
        "program \"v\" is on the vendor \"w\", which the judge's seed does not declare"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_that_cannot_be_read_for_its_program_is_the_acts_outcome() {
    let acting = Acting::new(programs(CONSENT), Solvers::none());
    for err in [
        PageError::Tool("the connection closed".into()),
        PageError::Moved("the document went".into()),
    ] {
        let mut page = FakePage {
            fails: Some(err.clone()),
            ..FakePage::with(&["#banner", "#agree"])
        };
        let act = acting
            .on(
                &mut page,
                &mut FakeSight::default(),
                seen("consent"),
                &Verb::ALL,
                "US",
                &mut Done::default(),
                deadline(),
                None,
            )
            .await;
        assert!(matches!(&act, Act::Unread(e) if *e == err), "{act:?}");
        assert!(page.calls().is_empty(), "nothing done");
    }
    // An answer that is no program's index is no answer.
    let mut page = FakePage {
        answers: vec![("findIndex", serde_json::json!("two"))],
        ..FakePage::with(&["#banner"])
    };
    let act = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("consent"),
            &Verb::ALL,
            "US",
            &mut Done::default(),
            deadline(),
            None,
        )
        .await;
    assert!(matches!(&act, Act::Unread(PageError::Tool(_))), "{act:?}");
}
