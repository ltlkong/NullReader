#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use strum::VariantArray as _;

use async_trait::async_trait;
use nr_shared::model::{Action, Failure, FailureReason, LoopRun, Verb};
use tokio::time::Instant;

use super::*;
use crate::actions::Snapshots;
use crate::actions::fake::{CountedActs, FakePage, FakeSight};
use crate::actions::program::{Program, Set};
use crate::actions::solve::{Given, Outside, Solver};
use crate::interfaces::helpers::Exit;

/// What the acts of a step's own actions are told to, when a test does not count them.
fn acts() -> Arc<dyn crate::actions::Acts> {
    Arc::new(CountedActs::default())
}

fn programs(yaml: &str) -> Programs {
    let listed: Vec<Program> = serde_saphyr::from_str(yaml).unwrap();
    Programs::new(set(listed).unwrap())
}

/// The base seed's strokes.
const STROKES: crate::actions::pace::Strokes = crate::actions::pace::Strokes {
    count: 3,
    over: [0.3, 0.7],
    pause_ms: 200,
};

/// The `programs`, checked, with the base seed's strokes.
fn set(programs: Vec<Program>) -> Result<Set, String> {
    Set::new(programs, STROKES)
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
            Verb::VARIANTS,
            Some(Country::from_static("US")),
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
    let calls: Vec<String> = page
        .calls()
        .into_iter()
        .filter(|c| !["move ", "down ", "up "].iter().any(|p| c.starts_with(p)))
        .collect();
    assert_eq!(
        calls,
        ["wait_for #agree", "wait_for #agree", "click #agree"]
    );
    // Judged again and still a wall: the program does not run twice.
    let again = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("consent"),
            Verb::VARIANTS,
            Some(Country::from_static("US")),
            &mut done,
            deadline(),
            None,
        )
        .await;
    assert!(matches!(again, Act::Nothing), "{again:?}");
}

#[tokio::test(start_paused = true)]
async fn a_program_whose_present_the_page_reads_as_no_selector_does_not_run() {
    let refused = "
- id: unread
  on: { check: consent, present: 'div[' }
  steps: [{ type: click, selector: '#other' }]
- id: platform
  on: { check: consent, present: '#banner' }
  steps: [{ type: click, selector: '#agree' }]
";
    let acting = Acting::new(programs(refused), Solvers::none());
    let mut page = FakePage::with(&["#banner", "#agree", "#other"]);
    let act = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("consent"),
            Verb::VARIANTS,
            Some(Country::from_static("US")),
            &mut Done::default(),
            deadline(),
            None,
        )
        .await;
    assert!(
        matches!(&act, Act::Program { id, outcome: Ok(()) } if id == "platform"),
        "{act:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_is_done_about_what_no_program_is_on_or_cannot_be_run() {
    let acting = Acting::new(programs(CONSENT), Solvers::none());
    let mut page = FakePage::with(&["#banner", "select"]);
    let mut done = Done::default();
    for (seen, can) in [
        (seen("captcha"), Verb::VARIANTS),
        // A page that cannot click.
        (seen("consent"), &[Verb::WaitFor, Verb::Select][..]),
        // A page that cannot select.
        (seen("choose-market"), &[Verb::Click][..]),
        (Seen::default(), Verb::VARIANTS),
    ] {
        let act = acting
            .on(
                &mut page,
                &mut FakeSight::default(),
                seen,
                can,
                Some(Country::from_static("DE")),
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
            Verb::VARIANTS,
            Some(Country::from_static("DE")),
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
            Verb::VARIANTS,
            Some(Country::from_static("US")),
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
            Verb::VARIANTS,
            Some(Country::from_static("US")),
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
            Verb::VARIANTS,
            Some(Country::from_static("US")),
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
                Verb::VARIANTS,
                Some(Country::from_static("US")),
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
                Verb::VARIANTS,
                Some(Country::from_static("US")),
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
                Verb::VARIANTS,
                Some(Country::from_static("US")),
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

/// Acts until its deadline, as a unit waiting on a page that never goes on does.
struct Waits {
    asks: bool,
}

#[async_trait]
impl Solver for Waits {
    async fn solve(
        &self,
        _: &mut dyn Page,
        _: &str,
        _: Option<&str>,
        _: Given<'_>,
        deadline: Instant,
    ) -> Result<(), Failure> {
        tokio::time::sleep_until(deadline).await;
        Err(Failure::new(FailureReason::Unsolved, "out of time"))
    }
    fn asks_outside(&self) -> bool {
        self.asks
    }
}

/// A unit acts within the time the check it acts on is given: past it, the check is not passed.
/// One that asks an outside service has the step's deadline alone.
#[tokio::test(start_paused = true)]
async fn a_unit_acts_within_its_checks_time_but_one_asking_a_service() {
    let exit = exit();
    for asks in [false, true] {
        let acting = Acting::new(
            Programs::default(),
            Solvers::none().with(&["slider"], Waits { asks }),
        );
        let started = Instant::now();
        let over = started + Duration::from_secs(8);
        let step = started + Duration::from_secs(90);
        let mut sight = FakeSight {
            check_over_at: Some(over),
            ..FakeSight::default()
        };
        let act = acting
            .on(
                &mut FakePage::default(),
                &mut sight,
                seen("slider"),
                Verb::VARIANTS,
                Some(Country::from_static("US")),
                &mut Done::default(),
                deadline(),
                Some(Outside {
                    deadline: step,
                    exit: Some(&exit),
                }),
            )
            .await;
        let Act::Solver {
            outcome: Err(failure),
            ..
        } = act
        else {
            panic!("{act:?}");
        };
        if asks {
            assert_eq!(failure.reason, FailureReason::Unsolved);
            assert_eq!(Instant::now(), step, "the step's deadline");
        } else {
            assert_eq!(failure.reason, FailureReason::Timeout);
            assert_eq!(failure.message, "slider: not passed within the check's time");
            assert_eq!(Instant::now(), over, "the check's time");
        }
    }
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
            Verb::VARIANTS,
            Some(Country::from_static("US")),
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
            &mut Requested::new(
                &actions,
                None,
                Snapshots::new(usize::MAX, deadline()),
                acts(),
            ),
            deadline(),
        )
        .await
        .unwrap();
    let held = format!("read {HELD}");
    let calls: Vec<String> = page
        .calls()
        .into_iter()
        // A move's glide ends at its point.
        .filter(|c| c.starts_with("press") || c == "move 1,2" || c == "move 3,4" || *c == held)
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
            &mut Requested::new(
                &actions,
                None,
                Snapshots::new(usize::MAX, deadline()),
                acts(),
            ),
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
            &mut Requested::new(
                &actions,
                Some("video-page"),
                Snapshots::new(usize::MAX, deadline()),
                acts(),
            ),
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

/// A pager: a capture of each page, then its next link, which the page has `pages - 1` times.
fn pager(pages: usize) -> (FakePage, Vec<Action>) {
    let page = FakePage::with(&["#list", "#next"]);
    if pages > 1 {
        page.clicks_left
            .lock()
            .unwrap()
            .insert("#next".into(), pages - 1);
    } else {
        page.present.lock().unwrap().remove("#next");
    }
    let body = vec![
        Action::Capture {
            name: "page".into(),
        },
        Action::Click {
            selector: "#next".into(),
            optional: false,
        },
    ];
    (page, body)
}

/// The actions run on `page` at rest, as a request's: how its loops went, and the snapshots taken.
async fn requested(
    page: &mut FakePage,
    actions: &[Action],
) -> (Result<Vec<LoopRun>, Failure>, Vec<crate::actions::Snapshot>) {
    let acting = Acting::new(Programs::default(), Solvers::none());
    let mut running = Requested::new(
        actions,
        None,
        Snapshots::new(usize::MAX, deadline()),
        acts(),
    );
    let ran = acting
        .request(
            page,
            &mut FakeSight::resting_at(Instant::now()),
            &mut running,
            deadline(),
        )
        .await;
    let (taken, loops) = running.into_taken();
    let ran = ran.map(|stopped| {
        assert_eq!(stopped, Requesting::Done);
        loops
    });
    (ran, taken)
}

#[tokio::test(start_paused = true)]
async fn a_loop_ends_at_the_turn_whose_target_the_page_lacks() {
    let (mut page, body) = pager(3);
    let actions = [Action::Loop {
        times: 10,
        actions: body,
    }];
    let (ran, taken) = requested(&mut page, &actions).await;
    let loops = ran.unwrap();
    assert_eq!(loops.len(), 1);
    assert_eq!((loops[0].action, loops[0].turns), (0, 2));
    let ended = loops[0].ended.as_deref().unwrap();
    assert!(
        ended.starts_with("action #0.1 (turn 3) click \"#next\" ended it: no element matches"),
        "{ended}"
    );
    // A snapshot a turn, each under the capture's name.
    assert_eq!(taken.len(), 3);
    assert!(taken.iter().all(|snapshot| snapshot.name == "page"));
    let clicks = page.calls().iter().filter(|c| *c == "click #next").count();
    assert_eq!(clicks, 2);
}

#[tokio::test(start_paused = true)]
async fn a_loop_runs_its_times_at_most() {
    let (mut page, body) = pager(10);
    let actions = [
        Action::Press { key: "Tab".into() },
        Action::Loop {
            times: 3,
            actions: body,
        },
    ];
    let (ran, taken) = requested(&mut page, &actions).await;
    assert_eq!(
        ran.unwrap(),
        [LoopRun {
            action: 1,
            turns: 3,
            ended: None,
        }]
    );
    assert_eq!(taken.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_loops_last_turn_ends_at_its_last_capture() {
    let clicks = |page: &FakePage| page.calls().iter().filter(|c| *c == "click #next").count();
    // A page read, then its next link: three pages read, two next links followed, none to a page
    // no turn reads.
    let (mut page, body) = pager(10);
    let actions = [Action::Loop {
        times: 3,
        actions: body,
    }];
    let (ran, taken) = requested(&mut page, &actions).await;
    assert_eq!(
        ran.unwrap(),
        [LoopRun {
            action: 0,
            turns: 3,
            ended: None,
        }]
    );
    assert_eq!((taken.len(), clicks(&page)), (3, 2));
    // The next link, then the page read: each turn runs whole.
    let (mut page, body) = pager(10);
    let actions = [Action::Loop {
        times: 3,
        actions: body.into_iter().rev().collect(),
    }];
    let (_, taken) = requested(&mut page, &actions).await;
    assert_eq!((taken.len(), clicks(&page)), (3, 3));
    // No capture: each turn runs whole.
    let (mut page, mut body) = pager(10);
    body.remove(0);
    let actions = [Action::Loop {
        times: 3,
        actions: body,
    }];
    let (_, taken) = requested(&mut page, &actions).await;
    assert_eq!((taken.len(), clicks(&page)), (0, 3));
}

#[tokio::test(start_paused = true)]
async fn a_loops_optional_action_is_passed_over_and_the_turn_goes_on() {
    let (mut page, mut body) = pager(2);
    body.insert(
        0,
        Action::Click {
            selector: "#more".into(),
            optional: true,
        },
    );
    let actions = [Action::Loop {
        times: 5,
        actions: body,
    }];
    let (ran, taken) = requested(&mut page, &actions).await;
    let loops = ran.unwrap();
    assert_eq!(loops[0].turns, 1);
    assert!(
        loops[0].ended.as_deref().unwrap().contains("#0.2 (turn 2)"),
        "{loops:?}"
    );
    assert_eq!(taken.len(), 2);
    // A first action whose target is missing ends the loop with no turn run.
    let (mut page, body) = pager(1);
    let actions = [Action::Loop {
        times: 5,
        actions: body.into_iter().rev().collect(),
    }];
    let (ran, taken) = requested(&mut page, &actions).await;
    let loops = ran.unwrap();
    assert_eq!(loops[0].turns, 0);
    assert!(
        loops[0].ended.as_deref().unwrap().contains("#0.0 (turn 1)"),
        "{loops:?}"
    );
    assert!(taken.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_loops_other_failure_fails_the_step_as_out_of_one() {
    let (mut page, body) = pager(3);
    page.fails = Some(PageError::Tool("the connection closed".into()));
    let actions = [Action::Loop {
        times: 3,
        actions: body,
    }];
    let (ran, _) = requested(&mut page, &actions).await;
    let failure = ran.unwrap_err();
    assert_eq!(failure.reason, FailureReason::Engine);
    assert!(
        failure
            .message
            .starts_with("action #0.0 (turn 1) capture \"page\" failed"),
        "{}",
        failure.message
    );
}

/// The actions on `page` at rest run as far as they go: where they stopped.
async fn goes_on(page: &mut FakePage, running: &mut Requested<'_>) -> Requesting {
    Acting::new(Programs::default(), Solvers::none())
        .request(
            page,
            &mut FakeSight::resting_at(Instant::now()),
            running,
            deadline(),
        )
        .await
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_judge_stops_the_actions_and_they_go_on_after_it() {
    let mut page = FakePage::with(&["#go", "#list"]);
    let actions = [
        Action::Click {
            selector: "#go".into(),
            optional: false,
        },
        Action::Judge {},
        Action::Click {
            selector: "#list".into(),
            optional: false,
        },
        Action::Judge {},
    ];
    let mut running = Requested::new(
        &actions,
        None,
        Snapshots::new(usize::MAX, deadline()),
        acts(),
    );
    assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Judge);
    let clicks = |page: &FakePage| -> Vec<String> {
        page.calls()
            .into_iter()
            .filter(|c| c.starts_with("click"))
            .collect()
    };
    assert_eq!(clicks(&page), ["click #go"]);
    // On from the action after the judge, as far as the next.
    assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Judge);
    assert_eq!(clicks(&page), ["click #go", "click #list"]);
    // A judge the last action: nothing is left after it.
    assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Done);
    assert_eq!(clicks(&page).len(), 2);
    assert_eq!(running.into_taken(), (Vec::new(), Vec::new()));
}

#[tokio::test(start_paused = true)]
async fn a_judge_in_a_loop_goes_on_at_its_turn() {
    let (mut page, mut body) = pager(3);
    body.push(Action::Judge {});
    let actions = [Action::Loop {
        times: 10,
        actions: body,
    }];
    let mut running = Requested::new(
        &actions,
        None,
        Snapshots::new(usize::MAX, deadline()),
        acts(),
    );
    // A judge after each page's next link, the last of its turn: the next turn goes on from it.
    for _ in 0..2 {
        assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Judge);
    }
    assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Done);
    let (taken, loops) = running.into_taken();
    assert_eq!(taken.len(), 3);
    assert_eq!((loops[0].turns, loops.len()), (2, 1));
    assert!(
        loops[0].ended.as_deref().unwrap().contains("#0.1 (turn 3)"),
        "{loops:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_loop_the_step_ended_in_at_a_judge_says_so() {
    let (mut page, mut body) = pager(5);
    body.insert(1, Action::Judge {});
    let actions = [Action::Loop {
        times: 4,
        actions: body,
    }];
    let mut running = Requested::new(
        &actions,
        None,
        Snapshots::new(usize::MAX, deadline()),
        acts(),
    );
    assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Judge);
    assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Judge);
    // The page the second judge waited for was not whole: the step ended there.
    let (taken, loops) = running.into_taken();
    assert_eq!(taken.len(), 2);
    assert_eq!(
        loops,
        [LoopRun {
            action: 0,
            turns: 1,
            ended: Some("the page judged at action #0.1 (turn 2) judge ended the step".into()),
        }]
    );
}

/// Each act of a loop's actions counts, turn after turn: each click, not a capture or a judge.
#[tokio::test(start_paused = true)]
async fn each_act_of_each_turn_of_a_loop_begins_the_next() {
    let (mut page, mut body) = pager(3);
    body.push(Action::Judge {});
    let actions = [Action::Loop {
        times: 10,
        actions: body,
    }];
    let counted = Arc::new(CountedActs::default());
    let mut running = Requested::new(
        &actions,
        None,
        Snapshots::new(usize::MAX, deadline()),
        counted.clone(),
    );
    for began in 1..=2 {
        assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Judge);
        assert_eq!(counted.began(), began);
    }
    // The third turn's click finds no next link: no act.
    assert_eq!(goes_on(&mut page, &mut running).await, Requesting::Done);
    assert_eq!(counted.began(), 2);
}

#[test]
fn what_acting_names_is_what_the_judge_declares() {
    let consent = set(serde_saphyr::from_str(CONSENT).unwrap()).unwrap();
    let solvers = Solvers::none().with(&["captcha"], Unit(Arc::default()));
    let declared = |names: &'static [&'static str]| move |n: &str| names.contains(&n);
    let checks = declared(&["consent", "choose-market", "captcha"]);
    check_names(&consent, &solvers, checks, declared(&[])).unwrap();
    let e = check_names(
        &consent,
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
        &consent,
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
        &set(vendors).unwrap(),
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
                Verb::VARIANTS,
                Some(Country::from_static("US")),
                &mut Done::default(),
                deadline(),
                None,
            )
            .await;
        assert!(matches!(&act, Act::Unread(e) if *e == err), "{act:?}");
        assert!(page.calls().is_empty(), "nothing done");
    }
    // An answer that is no list of matches is no answer.
    let mut page = FakePage {
        answers: vec![("querySelector(s)", serde_json::json!("two"))],
        ..FakePage::with(&["#banner"])
    };
    let act = acting
        .on(
            &mut page,
            &mut FakeSight::default(),
            seen("consent"),
            Verb::VARIANTS,
            Some(Country::from_static("US")),
            &mut Done::default(),
            deadline(),
            None,
        )
        .await;
    assert!(matches!(&act, Act::Unread(PageError::Tool(_))), "{act:?}");
}
