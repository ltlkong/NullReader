//! The state machine's scenarios against the in-memory store, and what only the in-memory store
//! shows plainly.

use std::sync::Arc;

use async_trait::async_trait;

use super::items::sample::{first_routes, plan, spec};
use super::scenarios::{
    self, Rig, parse_finished, report, routes_to_parse, scenario_tests, spec_to_parse,
    step_finished, store, take_parses, weigh, with_document,
};
use super::*;
use crate::model::made_up_kinds::{heavy_a, light_a};
use crate::model::{
    Answer, Ended, Failure, FailureReason, GroupKey, Means, ProxyKind, ProxyRef, ScraperKind,
    SessionRef, StepId, StepRecord, TaskEnd, Timings, Verdict, WaitedOn,
};
use crate::pool::{self, Claimed, Handled, ItemState, MemoryPoolStore, PoolStore};
use crate::proxy_pool::{ExitAddress, StepMark, TokenDrop};

const DEADLINE: u64 = scenarios::DEADLINE;

struct MemoryRig {
    store: Arc<MemoryTaskStore>,
    tasks: Tasks,
}

#[expect(
    clippy::unused_async,
    reason = "every backend's rig is made the same way: the live one's waits on Valkey"
)]
async fn memory_rig() -> MemoryRig {
    let store = Arc::new(MemoryTaskStore::default());
    MemoryRig {
        tasks: Tasks::new(store.clone(), Clock::simulated(0)),
        store,
    }
}

#[async_trait]
impl Rig for MemoryRig {
    fn tasks(&self) -> &Tasks {
        &self.tasks
    }

    fn pool(&self) -> Arc<dyn PoolStore> {
        self.store.memory_pool().clone()
    }

    async fn create(&self, spec: &TaskSpec) {
        self.store.create_now(spec.clone());
    }

    async fn snapshot(&self, id: TaskId) -> Option<TaskSnapshot> {
        self.store.inspect(|s| {
            s.tasks
                .get(&id)
                .and_then(super::memory::MemoryTask::snapshot)
        })
    }

    async fn cancelled(&self, id: TaskId) -> Vec<StepId> {
        let mut steps: Vec<StepId> = self.store.inspect(|s| {
            s.cancels
                .iter()
                .filter(|c| c.task_id == id)
                .map(|c| c.step_id)
                .collect()
        });
        steps.sort_unstable();
        steps.dedup();
        steps
    }

    async fn timetable(&self) -> Vec<(TaskDue, u64)> {
        let mut entries = self.store.inspect(|s| s.timetable.clone());
        entries.sort_by_key(|(due, at)| (*at, due.member()));
        entries
    }

    async fn sync(&self) -> Vec<(SyncDue, u64)> {
        let mut entries = self.store.inspect(|s| s.sync.clone());
        entries.sort_by_key(|(due, at)| (*at, due.member()));
        entries
    }

    async fn running(&self, seed: &str, now_ms: u64) -> u64 {
        self.store.inspect(|s| s.running_on(seed, now_ms))
    }
}

scenario_tests!(memory_rig);

struct World {
    pool: Arc<MemoryPoolStore>,
    store: Arc<MemoryTaskStore>,
    tasks: Tasks,
    spec: TaskSpec,
}

impl World {
    /// A step's report, read with what a scraper's claim reads of its task.
    async fn report(&self, o: &StepRecord, now_ms: u64) {
        let start = self.store.step_start(o.task_id, o.step_id).await.unwrap();
        self.tasks.step_finished(&start, o, now_ms).await.unwrap();
    }

    /// The planner's write that adds the last route, step 2 (heavy), at `now_ms`, to the task as it
    /// reads it now.
    async fn add_last(&self, now_ms: u64) {
        let read = task(self).snapshot().expect("the task is live");
        let counted = read.counters();
        let mut p = read.plan.expect("planned");
        p.heard = read.attempts.iter().map(|a| a.step_id).collect();
        p.heard.extend(read.given_up.iter().map(|g| g.step_id));
        p.heard.sort_unstable();
        let from = p.steps.len();
        p.steps.push(plan().steps[2].clone());
        assert_eq!(
            self.tasks
                .planned(&self.spec, &p, from, counted, now_ms)
                .await
                .unwrap(),
            Once::Now
        );
    }
}

/// A task planned at 1 s: its first routes, steps 0 (light) and 1, set in their pools.
async fn world() -> World {
    let pool = Arc::new(MemoryPoolStore::default());
    let store = Arc::new(MemoryTaskStore::with_pool(pool.clone()));
    let tasks = Tasks::new(store.clone(), Clock::simulated(0));
    let spec = spec(DEADLINE);
    store.create_now(spec.clone());
    let mut plan = first_routes();
    plan.steps[1].proxy = Some(ProxyRef {
        id: "isp".into(),
        kind: ProxyKind::Isp,
        sticky_ms: None,
        url: Some("http://isp:1".into()),
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: None,
    });
    assert_eq!(
        tasks
            .planned(&spec, &plan, 0, Counters::default(), 1_000)
            .await
            .unwrap(),
        Once::Now
    );
    World {
        pool,
        store,
        tasks,
        spec,
    }
}

/// What scrapers of a kind would pick right now (claimed and completed).
async fn pick(w: &World, kind: ScraperKind) -> Vec<Claimed<PickedStep>> {
    let steps = pool::steps(&kind);
    let picked = w.store.claim_steps(&steps, &[], 100, 0).await.unwrap();
    for step in &picked {
        w.pool.complete(&steps, &step.id).await.unwrap();
    }
    picked
}

/// What planners take of the task pool now.
async fn take_tasks(w: &World) -> usize {
    w.store.claim_tasks(10, 0).await.unwrap().len()
}

fn record(w: &World, step: u16, failure: Option<Failure>) -> StepRecord {
    let mut o = report(&w.spec, step, failure);
    o.timings = Timings {
        ttfb_ms: Some(10),
        fetch_ms: Some(20),
        total_ms: 500,
        ..Timings::default()
    };
    o
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "a step's failure, as its record holds it"
)]
fn failed(reason: FailureReason) -> Option<Failure> {
    Some(Failure::new(reason, reason.as_str()))
}

fn task(w: &World) -> MemoryTask {
    w.store.inspect(|s| s.tasks[&w.spec.id].clone())
}

#[tokio::test]
async fn a_failed_route_hands_the_task_back_once_and_a_replay_does_nothing() {
    let w = world().await;
    pick(&w, light_a()).await;
    pick(&w, heavy_a()).await;

    w.report(&record(&w, 0, failed(FailureReason::Blocked)), 2_000)
        .await;
    let last = record(&w, 1, failed(FailureReason::Timeout));
    w.report(&last, 3_000).await;
    assert_eq!(take_tasks(&w).await, 1, "in the task pool once");

    // Replays of the last failure, once a planner took the task, neither set it there again nor
    // count another end.
    w.report(&last, 3_100).await;
    w.report(&last, 3_200).await;
    assert_eq!(take_tasks(&w).await, 0);
    let t = task(&w);
    assert!(t.result.is_none());
    assert_eq!(t.fields.get(fields::ENDS).map(String::as_str), Some("2"));

    // A route is offered when the planner sets it, and replays did not move the ones set before.
    w.add_last(3_300).await;
    let snapshot = task(&w).snapshot().unwrap();
    let offered: Vec<_> = snapshot
        .plan
        .unwrap()
        .steps
        .iter()
        .map(|s| s.offered_at_ms)
        .collect();
    assert_eq!(offered, vec![1_000, 1_000, 3_300]);
    let steps: Vec<_> = snapshot.attempts.iter().map(|a| a.step_id).collect();
    assert_eq!(steps, vec![0, 1]);
    let next = pick(&w, heavy_a()).await;
    assert_eq!(
        next.iter().map(|i| i.id.clone()).collect::<Vec<_>>(),
        vec![item_id(w.spec.id, 2)]
    );
}

#[tokio::test]
async fn replayed_outcomes_are_harmless() {
    let w = world().await;
    let won = record(&w, 1, None);
    for at in [3_000, 3_001, 3_002] {
        w.report(&won, at).await;
    }
    let t = task(&w);
    assert_eq!(
        (t.winner, t.fields.get(fields::ENDS).map(String::as_str)),
        (Some(1), Some("1")),
        "won and handed back once"
    );
    assert_eq!(w.store.inspect(|s| s.learned.len()), 1, "learned once");
    assert_eq!(
        w.store.inspect(|s| s.exits.clone()),
        vec![("isp".into(), "https://a.example".into(), None)],
        "the winner's exit is remembered"
    );
}

#[tokio::test]
async fn only_the_winners_capture_joins_the_pool_with_its_exit() {
    // The winner's capture joins the site's sessions with its exit.
    let w = world().await;
    let mut won = record(&w, 1, None);
    won.session_captured = Some(captured("won"));
    w.report(&won, 3_000).await;
    assert_eq!(
        w.store.inspect(|s| s.exits.clone()),
        vec![("isp".into(), "https://a.example".into(), Some("won".into()))]
    );

    // A step that captured and then failed: nothing is bound.
    let w = world().await;
    let mut short = record(&w, 1, failed(FailureReason::Blocked));
    short.session_captured = Some(captured("failed"));
    w.report(&short, 3_000).await;
    assert!(w.store.inspect(|s| s.exits.is_empty()));

    // A success that lost the race: its exit is remembered for the site's kind, its capture is not
    // bound.
    let w = world().await;
    w.report(&record(&w, 0, None), 2_000).await;
    let mut late = record(&w, 1, None);
    late.session_captured = Some(captured("lost"));
    w.report(&late, 3_000).await;
    assert_eq!(
        w.store.inspect(|s| s.exits.clone()),
        vec![("isp".into(), "https://a.example".into(), None)]
    );
}

#[tokio::test]
async fn a_win_hands_the_task_back_with_the_write_that_records_it() {
    let w = world().await;
    let won = record(&w, 1, None);
    let (pool, item) = (pool::steps(&heavy_a()), item_id(w.spec.id, 1));
    let (light, racer) = (pool::steps(&light_a()), item_id(w.spec.id, 0));
    let done = w
        .store
        .won(&Win {
            record: &won,
            item: StepItem {
                pool: &pool,
                id: &item,
            },
            parses: &[],
            dead_session: None,
            now_ms: 3_000,
        })
        .await
        .unwrap()
        .unwrap();
    assert!(done.first && done.won);
    let t = task(&w);
    assert_eq!(
        (t.winner, t.result.is_none()),
        (Some(1), true),
        "won; the planner ends it"
    );
    assert_eq!(
        w.pool.state_of(pool::TASKS, &w.spec.id.to_string()),
        ItemState::Open,
        "handed back"
    );
    assert_eq!(
        w.pool.state_of(&light, &racer),
        ItemState::Absent,
        "the racer's item left its pool"
    );
    assert!(
        w.store.inspect(|s| s
            .timetable
            .iter()
            .all(|(due, _)| !matches!(due, TaskDue::Store { .. }))),
        "nothing to store yet"
    );
    // A replay changes nothing, and hands nothing back.
    w.report(&won, 3_500).await;
    let t = task(&w);
    assert_eq!(t.fields.get(fields::ENDS).map(String::as_str), Some("1"));
    assert_eq!(t.winner, Some(1));
}

#[tokio::test]
async fn a_challenged_session_leaves_the_pool_with_the_failure() {
    let w = world().await;
    pick(&w, light_a()).await;
    pick(&w, heavy_a()).await;
    let challenged = record(&w, 0, failed(FailureReason::SessionExpired));
    w.report(&challenged, 2_000).await;
    w.report(&challenged, 2_050).await;
    w.report(&record(&w, 1, failed(FailureReason::Blocked)), 2_100)
        .await;
    assert_eq!(
        w.store.inspect(|s| s.discarded_sessions.clone()),
        vec!["k".to_string()]
    );
}

#[tokio::test]
async fn a_session_is_dropped_only_when_the_step_left_it_dead() {
    let w = world().await;
    pick(&w, light_a()).await;
    pick(&w, heavy_a()).await;
    // The session's bundle could not be handed over, and the page did not answer in time.
    let unavailable = Failure::new(FailureReason::Unavailable, "the worker did not answer")
        .waiting_on(crate::model::WaitedOn::Session);
    w.report(&record(&w, 0, Some(unavailable)), 2_000).await;
    w.report(&record(&w, 1, failed(FailureReason::Timeout)), 2_100)
        .await;
    assert!(
        w.store.inspect(|s| s.discarded_sessions.is_empty()),
        "the session is still the site's"
    );
}

#[tokio::test]
async fn a_session_that_got_a_whole_page_is_proven() {
    let w = world().await;
    pick(&w, light_a()).await;
    w.report(&record(&w, 0, None), 2_000).await;
    assert_eq!(
        w.store.inspect(|s| s.proven_sessions.clone()),
        vec!["k".to_string()]
    );
}

/// Owner, 2026-12-08: a session whose page met a check before it, which the step got past, was
/// refused at its age: it leaves the pool with the win's record, unproven, and the page is
/// delivered.
#[tokio::test]
async fn a_session_whose_page_met_a_check_first_leaves_the_pool_with_the_win() {
    let w = world().await;
    pick(&w, light_a()).await;
    let mut past = record(&w, 0, None);
    past.passed_check = Some(crate::model::CheckId::from_static("passes-by-itself"));
    w.report(&past, 2_000).await;
    w.report(&past, 2_050).await;
    w.store.inspect(|s| {
        assert_eq!(s.discarded_sessions, vec!["k".to_string()]);
        assert!(s.proven_sessions.is_empty(), "no proof of the session");
    });
    assert_eq!(task(&w).winner, Some(0), "the step won all the same");
}

/// Owner, 2026-12-08: a session whose page met a check first is dead whatever
/// its step ended with: a failure whose row kills no session leaves it out of the pool too.
#[tokio::test]
async fn a_session_whose_page_met_a_check_first_leaves_the_pool_with_any_failure() {
    let w = world().await;
    pick(&w, light_a()).await;
    let mut past = record(&w, 0, failed(FailureReason::Timeout));
    past.passed_check = Some(crate::model::CheckId::from_static("passes-by-itself"));
    w.report(&past, 2_000).await;
    w.store.inspect(|s| {
        assert_eq!(s.discarded_sessions, vec!["k".to_string()]);
        assert!(s.proven_sessions.is_empty(), "no proof of the session");
    });
}

#[tokio::test]
async fn the_sites_own_404_is_the_tasks_result_and_teaches_nothing() {
    let w = world().await;
    pick(&w, light_a()).await;
    let mut answer = record(&w, 0, None);
    answer.http_status = Some(404);
    answer.verdict = Some(Verdict {
        means: Some(Means::NotFound),
        rule: Some("status-404".into()),
        vendor: None,
        check: None,
    });
    answer.answer = Some(Answer::NotFound);
    answer.proxy_id = Some("isp-1".into());
    w.report(&answer, 2_000).await;
    let read = task(&w).snapshot().unwrap();
    let Some(decide::Won::Done(result)) = decide::won(&read, 2_100) else {
        panic!("won, and nothing to parse")
    };
    assert_eq!(result.status(), Ended::Success);
    assert_eq!(
        result.artifacts().len(),
        1,
        "the site's answer is delivered"
    );
    // It was delivered with the task's session and a seed, and says nothing of either, nor of the
    // site.
    w.store.inspect(|s| {
        assert!(s.proven_sessions.is_empty(), "no proof of the session");
        assert!(s.learned.is_empty(), "not learned as the site let in");
        assert!(s.marks.is_empty() && s.exits.is_empty());
    });
}

#[tokio::test]
async fn background_steps_only_leave_their_outcome() {
    let w = world().await;
    let mut job = record(&w, 0, None);
    job.task_id = uuid::Uuid::from_u128(99);
    job.session_captured = Some(SessionRef {
        storage_key: "new".into(),
        scraper: light_a(),
        created_at_ms: 5,
        expires_at_ms: 3_600_000,
        proven: false,
    });
    let background = StepStart {
        background: true,
        ..StepStart::default()
    };
    w.tasks
        .step_finished(&background, &job, 2_000)
        .await
        .unwrap();
    assert_eq!(w.store.inspect(|s| s.background.len()), 1);
    assert!(
        w.store
            .inspect(|s| s.learned.is_empty() && s.ended.is_empty())
    );
}

#[tokio::test]
async fn a_wiped_task_only_learns() {
    let store = Arc::new(MemoryTaskStore::default());
    let w = World {
        pool: Arc::new(MemoryPoolStore::default()),
        store: store.clone(),
        tasks: Tasks::new(store.clone(), Clock::simulated(0)),
        spec: spec(DEADLINE),
    };
    w.report(&record(&w, 0, failed(FailureReason::Blocked)), 1)
        .await;
    // Cancelled once its page was judged whole: it counts how long it ran.
    let mut canceled = record(&w, 1, failed(FailureReason::Canceled));
    canceled.verdict = Some(Verdict::whole());
    canceled.page_opened = true;
    w.report(&canceled, 1).await;
    // Cancelled before its document came: nothing (one whose document came counts its kind's time
    // to it, owner, 2026-12-08).
    let mut early = record(&w, 2, failed(FailureReason::Canceled));
    early.timings = Timings {
        total_ms: 500,
        ..Timings::default()
    };
    w.report(&early, 1).await;
    assert_eq!(
        store.inspect(|s| s.learned.len()),
        2,
        "a cancelled step judged counts how long it ran, one with nothing come nothing"
    );
    assert!(store.inspect(|s| s.tasks.is_empty()), "nothing recreated");
}

fn through(mut o: StepRecord, seed: &str) -> StepRecord {
    o.proxy_id = Some(seed.into());
    o
}

#[tokio::test]
async fn a_rate_limit_slows_the_seed_is_not_learned_and_the_task_moves_on() {
    let w = world().await;
    pick(&w, light_a()).await;
    pick(&w, heavy_a()).await;
    let mut limited = through(record(&w, 0, failed(FailureReason::RateLimited)), "local");
    limited.failure.as_mut().unwrap().retry_after_ms = Some(7_000);
    w.report(&limited, 2_000).await;
    // A new visitor whose address the site denied.
    let mut denied = through(record(&w, 1, failed(FailureReason::ExitRefused)), "isp");
    denied.state = crate::model::RouteState::New;
    w.report(&denied, 2_100).await;
    assert_eq!(
        w.store.inspect(|s| s.marks.clone()),
        vec![
            (
                "local".to_string(),
                None,
                "https://a.example".to_string(),
                StepMark::Slow {
                    retry_after_ms: Some(7_000)
                }
            ),
            (
                "isp".to_string(),
                Some(GroupKey::from_written("s:isp".into())),
                "https://a.example".to_string(),
                StepMark::Refused
            ),
        ],
        "an address denied marks its seed refused"
    );
    let seeds: Vec<_> = w.store.inspect(|s| {
        s.learned
            .iter()
            .flat_map(|c| &c.rows)
            .filter_map(|(row, _)| match row {
                crate::learning::Row::Exit { seed, .. } | crate::learning::Row::Door { seed } => {
                    Some(seed.clone())
                }
                _ => None,
            })
            .collect()
    });
    assert_eq!(
        seeds,
        ["isp"],
        "the rate limit is not learned, the address denied is, at the seed's door"
    );
    assert_eq!(
        task(&w)
            .fields
            .get(&fields::fail(0))
            .map(|f| f.contains("rate_limited")),
        Some(true),
        "the step still failed as rate limited"
    );
    assert_eq!(
        take_tasks(&w).await,
        1,
        "handed back to the planners as for any failure"
    );
}

/// The site refusing a visitor through a seed, new or carrying a session, marks the seed nothing
/// but the site's reply: the refusal is its kind's or its session's (owner, 2026-12-08).
#[tokio::test]
async fn a_refused_visitor_marks_its_seed_nothing_but_a_reply() {
    let w = world().await;
    pick(&w, light_a()).await;
    pick(&w, heavy_a()).await;
    let mut carrying = through(record(&w, 0, failed(FailureReason::Blocked)), "local");
    carrying.state = crate::model::RouteState::Session;
    w.report(&carrying, 2_000).await;
    let mut new = through(record(&w, 1, failed(FailureReason::Blocked)), "isp");
    new.state = crate::model::RouteState::New;
    w.report(&new, 2_100).await;
    assert_eq!(
        w.store.inspect(|s| s.marks.clone()),
        vec![
            (
                "local".to_string(),
                None,
                "https://a.example".to_string(),
                StepMark::Replied
            ),
            (
                "isp".to_string(),
                Some(GroupKey::from_written("s:isp".into())),
                "https://a.example".to_string(),
                StepMark::Replied
            ),
        ]
    );
}

/// A step's end that drops the site's token drops it in the write that records the end, the token
/// its step went out with; another end leaves it, and a replay drops nothing more (routes.md, **A
/// site's token on a rotating seed**).
#[tokio::test]
async fn a_refusal_through_a_rotating_seed_drops_the_sites_token_with_the_end() {
    let w = world().await;
    pick(&w, light_a()).await;
    pick(&w, heavy_a()).await;
    let with_token = |mut o: StepRecord, token: &str| {
        o.site_token = Some(token.into());
        o
    };
    let timed_out = with_token(
        through(record(&w, 0, failed(FailureReason::Timeout)), "rot"),
        "t0",
    );
    w.report(&timed_out, 2_000).await;
    assert!(
        w.store.inspect(|s| s.dropped_tokens.clone()).is_empty(),
        "a timeout leaves the token"
    );
    let refused = with_token(
        through(record(&w, 1, failed(FailureReason::ExitRefused)), "rot"),
        "t1",
    );
    for _ in 0..2 {
        w.report(&refused, 2_100).await;
    }
    assert_eq!(
        w.store.inspect(|s| s.dropped_tokens.clone()),
        [TokenDrop {
            origin: "https://a.example".into(),
            address: ExitAddress::through("rot", "t1"),
        }],
        "dropped once, with the end"
    );
}

#[tokio::test]
async fn proxy_failures_and_successes_mark_the_seed_once() {
    let w = world().await;
    // Step 1 went through `isp` as planned: its group comes from the plan.
    let refused = through(record(&w, 1, failed(FailureReason::ProxyConnect)), "isp");
    let broken = through(
        record(&w, 0, failed(FailureReason::ProxyUnavailable)),
        "rot",
    );
    for _ in 0..2 {
        w.report(&refused, 2_000).await;
        w.report(&broken, 2_000).await;
    }
    w.add_last(3_000).await;
    w.report(&through(record(&w, 2, None), "isp"), 9_000).await;
    let site = "https://a.example".to_string();
    assert_eq!(
        w.store.inspect(|s| s.marks.clone()),
        vec![
            (
                "isp".to_string(),
                Some(GroupKey::from_written("s:isp".into())),
                site.clone(),
                StepMark::LeaveOutGroup
            ),
            ("rot".to_string(), None, site.clone(), StepMark::Down),
            (
                "isp".to_string(),
                None,
                site,
                StepMark::Passed {
                    started_at_ms: 8_500
                }
            ),
        ],
        "replays mark nothing more"
    );
}

/// A step cancelled at its exit marks it held up once it went late there (2026-12-07: steps
/// cancelled at 3 s on a proxy's `CONNECT` left no mark); one cancelled there before marks nothing.
#[tokio::test]
async fn cancelled_steps_mark_their_exit_held_up_once_late_there_and_wiped_tasks_still_mark() {
    let w = world().await;
    let at_exit = |step| {
        let canceled = Failure::new(FailureReason::Canceled, "step canceled");
        let mut o = through(
            record(&w, step, Some(canceled.waiting_on(WaitedOn::Exit))),
            "isp",
        );
        o.http_status = None;
        o
    };
    w.report(&at_exit(0), 2_000).await;
    assert!(
        w.store.inspect(|s| s.marks.is_empty()),
        "cancelled at its exit before it went late"
    );
    let mut held_up = at_exit(1);
    held_up.late = Some(WaitedOn::Exit);
    w.report(&held_up, 2_000).await;
    assert_eq!(
        w.store.inspect(|s| s.marks.clone()),
        vec![(
            "isp".to_string(),
            Some(GroupKey::from_written("s:isp".into())),
            "https://a.example".to_string(),
            StepMark::HeldUp
        )]
    );

    let store = Arc::new(MemoryTaskStore::default());
    let gone = World {
        pool: Arc::new(MemoryPoolStore::default()),
        store: store.clone(),
        tasks: Tasks::new(store.clone(), Clock::simulated(0)),
        spec: w.spec.clone(),
    };
    let late = through(record(&w, 1, failed(FailureReason::RateLimited)), "isp");
    gone.report(&late, 3_000).await;
    assert_eq!(store.inspect(|s| s.marks.len()), 1);
    assert!(store.inspect(|s| s.learned.is_empty()), "not learned");
}

#[tokio::test]
async fn what_a_step_leaves_beyond_its_task_comes_after_and_cannot_change_it() {
    let errors = nr_testing::logs::errors();
    let w = world().await;
    w.store.fail_traces();
    pick(&w, light_a()).await;
    pick(&w, heavy_a()).await;
    // A failure still hands the task back, a success still wins and hands it back, though nothing
    // beyond the task is kept.
    for step in [0, 1] {
        let o = record(&w, step, failed(FailureReason::SessionExpired));
        w.report(&o, 2_000).await;
    }
    assert_eq!(take_tasks(&w).await, 1);
    w.add_last(3_000).await;
    assert_eq!(pick(&w, heavy_a()).await.len(), 1);
    w.report(&record(&w, 2, None), 9_000).await;
    assert_eq!(task(&w).winner, Some(2));
    assert_eq!(take_tasks(&w).await, 1, "handed back");
    w.store.inspect(|s| {
        assert!(s.learned.is_empty());
        // The dead session left the pool with the failure's own write.
        assert_eq!(s.discarded_sessions, vec!["k".to_string()]);
    });
    // A replay changes nothing.
    w.report(&record(&w, 2, None), 9_100).await;
    let t = task(&w);
    assert_eq!(
        (t.winner, t.fields.get(fields::ENDS).map(String::as_str)),
        (Some(2), Some("3"))
    );
    // What was not kept is reported.
    assert!(
        errors.said(&["beyond its task was not kept", "traces fail in this test"]),
        "{:?}",
        errors.lines()
    );
}

fn captured(key: &str) -> SessionRef {
    SessionRef {
        storage_key: key.into(),
        scraper: heavy_a(),
        created_at_ms: 2_500,
        expires_at_ms: 3_600_000,
        proven: false,
    }
}

#[tokio::test]
async fn nothing_is_written_to_a_task_that_is_gone() {
    let w = world().await;
    let read = task(&w).snapshot().unwrap();
    w.store.wipe(w.spec.id);
    let mut late = through(record(&w, 1, None), "isp");
    late.session_captured = Some(captured("late"));
    w.report(&late, 3_000).await;
    w.report(&record(&w, 0, failed(FailureReason::Blocked)), 3_000)
        .await;
    let late = decide::failed(&w.spec, Failure::internal("late"), TaskEnd::NoRoute, 3_000);
    assert!(matches!(
        w.tasks.end(&read, None, &late, 3_000).await.unwrap(),
        Ending::Gone
    ));
    assert_eq!(
        w.tasks
            .planned(&w.spec, &plan(), 0, Counters::default(), 3_000)
            .await
            .unwrap(),
        Once::Gone,
        "no plan, and no step set, for a task that is gone"
    );
    w.store.inspect(|s| {
        assert!(s.tasks.is_empty(), "nothing recreated");
        assert!(s.ended.is_empty() && s.answers.is_empty() && s.cancels.is_empty());
        assert_eq!(s.learned.len(), 2, "what they say of seed and site is kept");
    });
}

#[tokio::test]
async fn storing_a_task_answers_its_caller_sets_its_files_to_sync_and_announces_it() {
    let r = memory_rig().await;
    let spec = TaskSpec {
        reply_to: Some("planner-1".into()),
        ..spec_to_parse()
    };
    r.create(&spec).await;
    assert_eq!(
        r.tasks
            .planned(&spec, &routes_to_parse(), 0, Counters::default(), 1_000)
            .await
            .unwrap(),
        Once::Now
    );
    step_finished(&r, &with_document(&spec, 1), 2_000).await;
    // The racer comes too, short of its share (it has none of its own).
    step_finished(&r, &report(&spec, 0, None), 2_100).await;
    for parser in ["parser-a", "parser-b"] {
        for parse in take_parses(&r, parser).await {
            parse_finished(&r, &parse.spec, None, 2_500).await;
        }
    }
    let ended = weigh(&r, &[], 3_000).await.ended();
    store(&r, &ended).await;
    let sync = SyncDue { task: spec.id };
    let now = r.tasks.clock().now_ms();
    r.store.inspect(|s| {
        let answered: Vec<_> = s
            .answers
            .iter()
            .map(|(planner, result)| (planner.as_str(), result.status()))
            .collect();
        assert_eq!(answered, [("planner-1", Ended::Success)]);
        assert_eq!(s.ended.len(), 1);
        let e = &s.ended[0];
        assert_eq!(
            (
                e.status,
                e.winner().map(|s| s.scraper.clone()),
                e.steps.len(),
                e.ended.clone()
            ),
            (Ended::Success, Some(heavy_a()), 2, None)
        );
        assert_eq!(s.sync.len(), 1);
        assert_eq!(s.sync[0].0, sync, "every file under its one prefix moves");
        assert!(s.sync[0].1 <= now, "due as it was stored: at once");
    });
    // Stored again by a planner that read it live: neither answered, set to sync nor announced
    // again.
    store(&r, &ended).await;
    r.store.inspect(|s| {
        assert_eq!((s.answers.len(), s.ended.len()), (1, 1));
        assert_eq!(s.sync.len(), 1);
        assert_eq!(s.sync[0].0, sync);
    });
}

#[tokio::test]
async fn a_task_whose_live_data_was_gone_is_announced_from_its_request() {
    let r = memory_rig().await;
    let spec = spec(DEADLINE);
    let held = decide::failed(&spec, Failure::internal("lost"), TaskEnd::Deadline, 180_000);
    r.tasks.stored(&spec, None, &held).await.unwrap();
    r.store.inspect(|s| {
        assert!(s.answers.is_empty(), "no caller waits on it");
        assert_eq!(s.ended.len(), 1);
        let e = &s.ended[0];
        assert_eq!((e.status, e.steps.len()), (Ended::Failed, 0));
        assert_eq!(e.ended, Some(TaskEnd::Deadline));
        let synced: Vec<_> = s.sync.iter().map(|(sync, _)| sync.clone()).collect();
        assert_eq!(
            synced,
            [SyncDue { task: spec.id }],
            "its files are found under its one prefix, as no live data names them"
        );
    });
}

#[tokio::test]
async fn an_outcome_for_a_step_its_plan_does_not_hold_is_an_error() {
    let errors = nr_testing::logs::errors();
    let w = world().await;
    let start = w.store.step_start(w.spec.id, 0).await.unwrap();
    let o = record(&w, 9, None);
    assert_eq!(
        w.tasks.step_finished(&start, &o, 2_000).await.unwrap(),
        Handled::Done
    );
    let unplanned = StepStart {
        plan: None,
        ..start
    };
    assert_eq!(
        w.tasks
            .step_finished(&unplanned, &record(&w, 0, None), 2_000)
            .await
            .unwrap(),
        Handled::Done
    );
    assert!(
        errors.said(&["record for a step its plan does not hold"]),
        "{:?}",
        errors.lines()
    );
    assert!(
        errors.said(&["record for a task without a plan"]),
        "{:?}",
        errors.lines()
    );
}
