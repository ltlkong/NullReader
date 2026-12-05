//! A picked step is finished exactly once on every path, with who ran it, when it was claimed and
//! what was known when it stopped (its traffic among it).

#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

mod contract;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use futures::FutureExt;
use nr_shared::cancel::{CancelRegistry, CancelSignal};
use nr_shared::model::{Failure, FailureReason, ScrapeJob, StepId, StepRecord, TaskId};
use nr_shared::pool::{self, Claim, Claimed, Handled, Picked, PickerConfig, PoolItem, PoolStore};
use nr_shared::tasks::{PickedStep, StepStart};
use nr_shared::time::Clock;
use nr_testing::pool::MemoryPoolStore;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::draft::Draft;
use super::{Report, Runner, StepRunner, StepWork};
use nr_testing::kinds::light_a;

/// Behaves according to the job's URL path.
struct FakeWork;

#[async_trait]
impl StepWork for FakeWork {
    async fn run(
        &self,
        job: &ScrapeJob,
        _: &StepStart,
        draft: &mut Draft,
        _: Instant,
    ) -> Result<(), Failure> {
        // Cancelled before it started: what the task read says first.
        if job.url.ends_with("/canceled-before") {
            return Err(Failure::new(
                FailureReason::Canceled,
                "cancelled before it started",
            ));
        }
        // The headers come 40 ms in; the rest depends on the path.
        tokio::time::sleep(Duration::from_millis(40)).await;
        draft.http_status = Some(200);
        draft.timings.ttfb_ms = Some(40);
        match job.url.rsplit('/').next().unwrap() {
            "ok" => {
                tokio::time::sleep(Duration::from_millis(260)).await;
                draft.timings.fetch_ms = Some(300);
                Ok(())
            }
            "fail" => Err(Failure::new(FailureReason::SessionExpired, "refused")),
            "panic" => panic!("engine bug"),
            // Runs until cancelled or out of time.
            _ => std::future::pending().await,
        }
    }
}

/// The records reported, and the steps told late with when.
#[derive(Default)]
struct Recorder(Mutex<Vec<StepRecord>>, Mutex<Vec<(StepId, Instant)>>);

#[async_trait]
impl Report for Recorder {
    async fn step_finished(
        &self,
        record: &StepRecord,
        _: &StepStart,
        _deadline_at_ms: u64,
    ) -> Handled {
        self.0.lock().unwrap().push(record.clone());
        Handled::Done
    }

    async fn late(&self, _: TaskId, step: StepId) {
        self.1.lock().unwrap().push((step, Instant::now()));
    }
}

fn job(step_id: StepId, path: &str, deadline_at_ms: u64) -> ScrapeJob {
    serde_json::from_value(serde_json::json!({
        "task_id": TaskId::nil(), "step_id": step_id, "delivers": "page", "loads": "whole", "url": format!("https://a.example/{path}"),
        "site": {"origin": "https://a.example", "template": null}, "proxy": {"id": "local", "kind": "local", "url": null}, "route": {"state": "new"}, "capture_session": false,
        "actions": [], "deadline_at_ms": deadline_at_ms, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn every_picked_step_is_finished_exactly_once() {
    let pool = Arc::new(MemoryPoolStore::default());
    let name = pool::steps(&light_a());
    let cancels = CancelRegistry::new();
    let recorder = Arc::new(Recorder::default());
    let by = Runner {
        scraper: light_a(),
        instance: "scraper-light-a-test".into(),
    };
    let clock = Clock::simulated(1_700_000_000_000);
    let runner = StepRunner::new(
        by,
        Arc::new(FakeWork),
        recorder.clone(),
        cancels.clone(),
        clock,
    );

    let soon = clock.now_ms() + 5_000;
    let later = clock.now_ms() + 600_000;
    let jobs = [
        job(1, "ok", later),
        job(2, "fail", later),
        job(3, "hang", later), // cancelled while running
        job(4, "ok", 1),       // deadline already passed when picked
        job(5, "canceled-before", later),
        job(6, "panic", later),
        job(7, "hang", soon), // deadline reached while running
    ];
    for j in &jobs {
        let item = PoolItem {
            id: j.step_id.to_string(),
            tag: None,
        };
        pool.offer_now(&name, item, 0);
    }
    // What a claim builds each step from: its task, here the jobs by id.
    let by_id: Arc<HashMap<String, ScrapeJob>> = Arc::new(
        jobs.iter()
            .map(|j| (j.step_id.to_string(), j.clone()))
            .collect(),
    );

    let shutdown = CancellationToken::new();
    let cfg = PickerConfig {
        pool: name.clone(),
        capacity: nr_testing::machine::places(8),
        clock,
    };
    // Each step claimed with what a claim reads of its task: its job alone.
    let (claims, of) = (pool.clone(), name.clone());
    let claim: Claim<PickedStep> = Arc::new(move |prefer, max, now_ms| {
        let (pool, name, by_id) = (claims.clone(), of.clone(), by_id.clone());
        async move {
            let items = pool.claim_now(&name, &prefer, max, now_ms);
            Ok(items
                .into_iter()
                .map(|item| Claimed {
                    work: by_id
                        .get(&item.id)
                        .map(|job| PickedStep {
                            job: job.clone(),
                            start: StepStart::default(),
                        })
                        .into(),
                    id: item.id,
                })
                .collect())
        }
        .boxed()
    });
    let picker = tokio::spawn(pool::pick(
        pool.clone() as Arc<dyn PoolStore>,
        cfg,
        claim,
        Vec::new,
        shutdown.clone(),
        move |picked: Picked<PickedStep>| {
            let runner = runner.clone();
            async move { runner.handle(picked.work, picked.claimed_at_ms).await }
        },
    ));

    // The picker claims and the steps start at once.
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    // Simulated time runs timer by timer, so each step's phases are exact.
    tokio::time::sleep(Duration::from_millis(50)).await;
    cancels.cancel(CancelSignal {
        task_id: TaskId::nil(),
        step_id: 3,
    });
    tokio::time::sleep(Duration::from_secs(6)).await;
    // Let the last handlers report and complete their items (simulated time).
    let until = Instant::now() + Duration::from_secs(1);
    while !(recorder.0.lock().unwrap().len() == jobs.len() && pool.claimed_len(&name) == 0)
        && Instant::now() < until
    {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let reported = recorder.0.lock().unwrap().clone();
    let mut steps: Vec<StepId> = reported.iter().map(|o| o.step_id).collect();
    steps.sort_unstable();
    assert_eq!(
        steps,
        vec![1, 2, 3, 4, 5, 6, 7],
        "one step_finished per picked step"
    );

    let reason = |step: StepId| {
        reported
            .iter()
            .find(|o| o.step_id == step)
            .unwrap()
            .failure
            .as_ref()
            .map(|f| f.reason)
    };
    assert_eq!(reason(1), None);
    assert_eq!(reason(2), Some(FailureReason::SessionExpired));
    assert_eq!(reason(3), Some(FailureReason::Canceled));
    assert_eq!(reason(4), Some(FailureReason::Timeout));
    assert_eq!(reason(5), Some(FailureReason::Canceled));
    assert_eq!(reason(6), Some(FailureReason::Internal));
    assert_eq!(reason(7), Some(FailureReason::Timeout));
    // The seed is reported even for direct (`local`) connections.
    assert!(
        reported
            .iter()
            .all(|o| o.proxy_id.as_deref() == Some("local"))
    );
    // Who ran each and when it was claimed; what was known when it stopped.
    let of = |step: StepId| reported.iter().find(|o| o.step_id == step).unwrap();
    let picked_from = clock.now_ms() - 10_000;
    for o in &reported {
        assert_eq!(o.instance, "scraper-light-a-test");
        assert!(
            o.claimed_at_ms >= picked_from,
            "claimed at {}",
            o.claimed_at_ms
        );
    }
    let ok = of(1).timings.clone();
    assert_eq!(
        (ok.ttfb_ms, ok.fetch_ms, ok.total_ms),
        (Some(40), Some(300), 300)
    );
    let canceled = of(3).timings.clone();
    assert_eq!(
        (canceled.ttfb_ms, canceled.fetch_ms, canceled.total_ms),
        (Some(40), None, 50),
        "canceled 50 ms in, after its headers"
    );
    let timed_out = of(7).timings.clone();
    assert_eq!((timed_out.ttfb_ms, timed_out.fetch_ms), (Some(40), None));
    assert!(
        (4_990..=5_000).contains(&timed_out.total_ms),
        "ran until its deadline: {}",
        timed_out.total_ms
    );
    let never_started = of(5).timings.clone();
    assert_eq!((never_started.ttfb_ms, never_started.total_ms), (None, 0));

    // Nothing was left claimed or open in the pool.
    assert_eq!((pool.open_len(&name), pool.claimed_len(&name)), (0, 0));
    assert_eq!(cancels.active_steps(), 0);

    shutdown.cancel();
    picker.await.unwrap();
}

/// Sends and receives 400 bytes through its exit every 10 ms, five times.
#[derive(Default)]
struct Crossing(AtomicBool);

#[async_trait]
impl StepWork for Crossing {
    async fn run(
        &self,
        _: &ScrapeJob,
        _: &StepStart,
        draft: &mut Draft,
        _: Instant,
    ) -> Result<(), Failure> {
        self.0.store(true, Ordering::Relaxed);
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            draft.traffic.cross(400);
        }
        Ok(())
    }
}

/// A task's step: the page, loaded whole.
const PAGE: (&str, &str) = ("page", "whole");

/// A step that delivers and loads as the pair says, due `within_ms` from now, given `left` bytes of
/// its task's traffic.
fn given((delivers, loads): (&str, &str), left: u64, clock: Clock, within_ms: u64) -> ScrapeJob {
    serde_json::from_value(serde_json::json!({
        "task_id": TaskId::nil(), "step_id": 1, "delivers": delivers, "loads": loads, "url": "https://a.example/page",
        "site": {"origin": "https://a.example", "template": null}, "proxy": {"id": "local", "kind": "local", "url": null}, "route": {"state": "new"}, "capture_session": false,
        "actions": [], "deadline_at_ms": clock.now_ms() + within_ms, "country": "US", "traffic_left_bytes": left
    }))
    .unwrap()
}

/// What a runner of [`Crossing`] reports of a step that is `is` given `left` bytes, and whether its
/// work began.
async fn crossing(is: (&str, &str), left: u64) -> (StepRecord, bool) {
    let clock = Clock::simulated(1_700_000_000_000);
    let (work, recorder) = (Arc::new(Crossing::default()), Arc::new(Recorder::default()));
    let by = Runner {
        scraper: light_a(),
        instance: "scraper-light-a-test".into(),
    };
    let runner = StepRunner::new(
        by,
        work.clone(),
        recorder.clone(),
        CancelRegistry::new(),
        clock,
    );
    let picked = PickedStep {
        job: given(is, left, clock, 60_000),
        start: StepStart::default(),
    };
    assert_eq!(runner.handle(picked, clock.now_ms()).await, Handled::Done);
    let record = recorder.0.lock().unwrap().pop().unwrap();
    (record, work.0.load(Ordering::Relaxed))
}

#[tokio::test(start_paused = true)]
async fn a_step_taken_with_nothing_of_its_tasks_traffic_left_is_not_begun() {
    let (record, began) = crossing(PAGE, 0).await;
    assert!(!began, "nothing is sent");
    let failure = record.failure.unwrap();
    assert_eq!(failure.reason, FailureReason::UsageLimit);
    assert_eq!(
        failure.message,
        "not begun: its task's traffic was spent when the step was taken, nothing of it was left"
    );
    assert_eq!((record.traffic_bytes, record.timings.total_ms), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_step_that_spends_what_its_task_had_left_is_stopped_with_its_count() {
    let (record, began) = crossing(PAGE, 1_000).await;
    assert!(began);
    let failure = record.failure.unwrap();
    assert_eq!(failure.reason, FailureReason::UsageLimit);
    assert_eq!(
        failure.message,
        "stopped: its traffic is spent, 1200 bytes sent and received through the exit of the 1000 it was given when it was taken"
    );
    // Stopped as its third piece crossed, the rest never sent.
    assert_eq!((record.traffic_bytes, record.timings.total_ms), (1_200, 30));
}

#[tokio::test(start_paused = true)]
async fn a_step_within_what_its_task_had_left_carries_its_count() {
    let (record, _) = crossing(PAGE, 10_000).await;
    assert_eq!(
        record.failure, None,
        "stopped only once the count reaches it"
    );
    assert_eq!(record.traffic_bytes, 2_000);
}

#[tokio::test(start_paused = true)]
async fn a_background_step_is_stopped_as_a_users_step_is() {
    for kind in [("reply", "least"), ("session", "least")] {
        let (record, _) = crossing(kind, 1_000).await;
        let failure = record.failure.unwrap();
        assert_eq!(failure.reason, FailureReason::UsageLimit, "{kind:?}");
        assert_eq!(record.traffic_bytes, 1_200, "{kind:?}");
    }
}

/// Notes its document `document_ms` after it began (none: never) and ends 5 s after it began.
struct Documenting(Option<u64>);

#[async_trait]
impl StepWork for Documenting {
    async fn run(
        &self,
        _: &ScrapeJob,
        _: &StepStart,
        draft: &mut Draft,
        _: Instant,
    ) -> Result<(), Failure> {
        let began = Instant::now();
        if let Some(ms) = self.0 {
            tokio::time::sleep(Duration::from_millis(ms)).await;
            draft.notes.document_came();
        }
        tokio::time::sleep_until(began + Duration::from_secs(5)).await;
        Ok(())
    }
}

/// When a step its plan makes late `after_ms` after it was taken (none: never), whose document
/// comes `document_ms` after it began (none: never), was told late, and what it reported.
async fn timed(after_ms: Option<u64>, document_ms: Option<u64>) -> (Vec<Duration>, StepRecord) {
    let clock = Clock::simulated(1_700_000_000_000);
    let recorder = Arc::new(Recorder::default());
    let by = Runner {
        scraper: light_a(),
        instance: "scraper-light-a-test".into(),
    };
    let runner = StepRunner::new(
        by,
        Arc::new(Documenting(document_ms)),
        recorder.clone(),
        CancelRegistry::new(),
        clock,
    );
    let plan = serde_json::from_value(serde_json::json!({
        "site": {"origin": "https://a.example", "template": null},
        "steps": [{"id": 1, "kind": "light-a", "class": "light", "proxy": null, "route": {"state": "new"},
                   "capture_session": false, "timeout_ms": 60_000, "late_after_ms": after_ms,
                   "work": {"own": [], "conversions": []}}],
    }))
    .unwrap();
    let picked = PickedStep {
        job: given(PAGE, nr_shared::tasks::TRAFFIC_LIMIT_BYTES, clock, 60_000),
        start: StepStart {
            plan: Some(plan),
            ..StepStart::default()
        },
    };
    let began = Instant::now();
    assert_eq!(runner.handle(picked, clock.now_ms()).await, Handled::Done);
    let told = recorder
        .1
        .lock()
        .unwrap()
        .iter()
        .map(|(step, at)| {
            assert_eq!(*step, 1);
            *at - began
        })
        .collect();
    let record = recorder.0.lock().unwrap().pop().unwrap();
    (told, record)
}

#[tokio::test(start_paused = true)]
async fn a_step_whose_document_has_not_come_in_its_time_is_told_late_once_and_runs_on() {
    let (told, record) = timed(Some(2_000), None).await;
    assert_eq!(told, [Duration::from_secs(2)]);
    assert_eq!(
        (record.failure, record.timings.total_ms),
        (None, 5_000),
        "it runs on to its end"
    );
    let (told, _) = timed(Some(2_000), Some(3_000)).await;
    assert_eq!(told, [Duration::from_secs(2)], "a document after its time");
}

#[tokio::test(start_paused = true)]
async fn a_step_whose_document_came_in_its_time_or_that_has_none_is_never_late() {
    let (told, record) = timed(Some(2_000), Some(1_999)).await;
    assert!(told.is_empty());
    assert_eq!(record.failure, None);
    let (told, _) = timed(None, None).await;
    assert!(told.is_empty(), "a step its plan gives no time");
}
