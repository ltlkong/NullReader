use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::memory::MemoryTimetableStore;
use super::{Failed, TimetableStore, repeat, run};
use crate::bus::BusError;
use crate::time::Clock;

const BASE: u64 = 1_700_000_000_000;

type Ran = Arc<Mutex<Vec<(u32, u64)>>>;

/// What runs at or past it fails for its own reason, every time.
const OWN: u32 = 100;

/// A runner of `timetable` on a simulated clock that records each entry it runs with the time, an
/// entry in `fails` not reaching its store its first time, and one of [`OWN`] or more failing for
/// its own reason.
fn runner(
    timetable: &Arc<MemoryTimetableStore>,
    standing: Vec<u32>,
    fails: &[u32],
) -> (Ran, CancellationToken) {
    let ran: Ran = Arc::default();
    let shutdown = CancellationToken::new();
    let failing = Arc::new(Mutex::new(fails.to_vec()));
    let timetable: Arc<dyn TimetableStore> = timetable.clone();
    let recorded = ran.clone();
    tokio::spawn(run(
        timetable,
        Clock::simulated(BASE),
        standing,
        shutdown.clone(),
        move |entry: u32, now: u64| {
            recorded.lock().unwrap().push((entry, now));
            let mut failing = failing.lock().unwrap();
            let fails = failing.contains(&entry);
            failing.retain(|f| *f != entry);
            std::future::ready(if entry >= OWN {
                Err(Failed::of(anyhow::anyhow!("entry {entry} names nothing")))
            } else if fails {
                Err(Failed::from(BusError::Unreached(
                    "connection refused".into(),
                )))
            } else {
                Ok(())
            })
        },
    ));
    (ran, shutdown)
}

/// Sleep until `ms` after `start`.
async fn at(start: tokio::time::Instant, ms: u64) {
    tokio::time::sleep_until(start + Duration::from_millis(ms)).await;
}

fn entries(ran: &Ran) -> Vec<u32> {
    ran.lock().unwrap().iter().map(|(e, _)| *e).collect()
}

#[tokio::test(start_paused = true)]
async fn entries_run_when_due_and_an_earlier_one_wakes_the_runner() {
    let timetable = Arc::new(MemoryTimetableStore::default());
    let dyn_timetable: Arc<dyn TimetableStore> = timetable.clone();
    dyn_timetable.schedule(&1u32, BASE + 1_000).await.unwrap();
    let start = tokio::time::Instant::now();
    let (ran, _shutdown) = runner(&timetable, vec![], &[]);

    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(entries(&ran).is_empty(), "nothing is due yet");
    dyn_timetable.schedule(&2u32, BASE + 700).await.unwrap();

    at(start, 800).await;
    assert_eq!(
        *ran.lock().unwrap(),
        vec![(2, BASE + 700)],
        "the entry added earlier than the next one woke the runner"
    );
    at(start, 1_100).await;
    assert_eq!(entries(&ran), vec![2, 1]);
    assert!(timetable.entries().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_failed_entry_runs_again_shortly() {
    let timetable = Arc::new(MemoryTimetableStore::default());
    let dyn_timetable: Arc<dyn TimetableStore> = timetable.clone();
    dyn_timetable.schedule(&1u32, BASE).await.unwrap();
    let start = tokio::time::Instant::now();
    let (ran, _shutdown) = runner(&timetable, vec![], &[1]);

    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(entries(&ran), vec![1]);
    let (_, again) = timetable.entries()[0].clone();
    assert!(
        (BASE + 500..=BASE + 1_000).contains(&again),
        "put back a second at most, jittered"
    );
    at(start, 1_100).await;
    assert_eq!(entries(&ran), vec![1, 1], "run again, and done");
    assert!(timetable.entries().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_entry_failing_for_its_own_reason_is_an_error_and_ended() {
    let errors = nr_testing::logs::errors();
    let timetable = Arc::new(MemoryTimetableStore::default());
    let dyn_timetable: Arc<dyn TimetableStore> = timetable.clone();
    dyn_timetable.schedule(&OWN, BASE).await.unwrap();
    let (ran, _shutdown) = runner(&timetable, vec![], &[]);

    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(entries(&ran), vec![OWN], "run once");
    assert!(timetable.entries().is_empty(), "ended");
    assert!(
        errors.said(&["failed for its own reason", "entry 100 names nothing"]),
        "{:?}",
        errors.lines()
    );
}

#[test]
fn a_store_not_reached_is_told_apart_from_a_runs_own_fault() {
    let unreached = |err: anyhow::Error| matches!(Failed::of(err), Failed::Unreached(_));
    let store = || BusError::Unreached("connection refused".into());
    assert!(unreached(store().into()));
    assert!(unreached(
        anyhow::Error::from(store()).context("the task's data")
    ));
    assert!(matches!(Failed::from(store()), Failed::Unreached(_)));
    let decode = BusError::Decode {
        key: "k".into(),
        what: "no JSON".into(),
        source: None,
    };
    assert!(matches!(Failed::from(decode), Failed::Own(_)));
    let refused = || BusError::Refused("ERR user_script:1: attempt to index a nil value".into());
    assert!(matches!(Failed::from(refused()), Failed::Own(_)));
    assert!(!unreached(
        anyhow::Error::from(refused()).context("the task's data")
    ));
    assert!(!unreached(anyhow::anyhow!("unknown store s3")));
}

#[cfg(feature = "postgres")]
#[test]
fn postgres_not_reached_is_told_by_the_records_error() {
    use crate::records::Error;
    let unreached =
        |err: Error| matches!(Failed::of(anyhow::Error::from(err)), Failed::Unreached(_));
    assert!(unreached(Error::from(sqlx::Error::PoolTimedOut)));
    assert!(!unreached(Error::from(sqlx::Error::RowNotFound)));
    assert!(matches!(
        Failed::of(anyhow::Error::from(sqlx::Error::PoolTimedOut)),
        Failed::Own(_)
    ));
}

#[tokio::test(start_paused = true)]
async fn standing_entries_are_given_back_when_missing() {
    let timetable = Arc::new(MemoryTimetableStore::default());
    let dyn_timetable: Arc<dyn TimetableStore> = timetable.clone();
    dyn_timetable.schedule(&8u32, BASE + 10_000).await.unwrap();
    let start = tokio::time::Instant::now();
    let (ran, _shutdown) = runner(&timetable, vec![7, 8], &[]);

    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(entries(&ran), vec![7], "the missing one runs at once");
    at(start, 9_000).await;
    assert_eq!(entries(&ran), vec![7], "the one there keeps its time");
    at(start, 10_100).await;
    assert_eq!(entries(&ran), vec![7, 8]);
}

#[tokio::test(start_paused = true)]
async fn an_entry_that_does_not_read_is_an_error_and_ended() {
    let errors = nr_testing::logs::errors();
    let timetable = Arc::new(MemoryTimetableStore::default());
    timetable.add("not an entry", BASE).await.unwrap();
    timetable.add("3", BASE).await.unwrap();
    let (ran, _shutdown) = runner(&timetable, vec![], &[]);

    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(entries(&ran), vec![3]);
    assert!(timetable.entries().is_empty());
    assert!(
        errors.said(&["does not read is ended", "entry=not an entry"]),
        "{:?}",
        errors.lines()
    );
}

/// A pass that fails runs again after a wait that grows while passes keep failing.
#[tokio::test(start_paused = true)]
async fn a_repeated_pass_backs_off_while_it_fails_and_sleeps_until_it_is_due() {
    use crate::retry::Backoff;

    let clock = Clock::simulated(BASE);
    let shutdown = CancellationToken::new();
    let ran = Arc::new(Mutex::new(Vec::new()));
    // Fails three times, then succeeds once (next due ten minutes on), then fails once more.
    let outcomes = Arc::new(Mutex::new(vec![false, false, false, true, false]));
    let recorded = ran.clone();
    let start = tokio::time::Instant::now();
    tokio::spawn(repeat(
        clock,
        Backoff::new(Duration::from_secs(1), Duration::from_secs(60)),
        shutdown.clone(),
        "a test pass",
        move || {
            let now = clock.now_ms();
            recorded.lock().unwrap().push(now - BASE);
            let ok = {
                let mut outcomes = outcomes.lock().unwrap();
                if outcomes.is_empty() {
                    true
                } else {
                    outcomes.remove(0)
                }
            };
            std::future::ready(if ok {
                Ok(now + 600_000)
            } else {
                Err::<u64, Box<dyn std::error::Error + Send + Sync>>(
                    BusError::Unreached("connection refused".into()).into(),
                )
            })
        },
    ));
    at(start, 700_000).await;
    shutdown.cancel();
    let ran = ran.lock().unwrap().clone();
    assert_eq!(ran.len(), 6, "{ran:?}");
    assert_eq!(ran[0], 0);
    let waits: Vec<u64> = ran.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(
        waits[0] <= 1_000 && waits[0] <= waits[1] && waits[1] <= waits[2],
        "the waits grow while it fails: {waits:?}"
    );
    assert_eq!(waits[3], 600_000, "then it sleeps until it is due");
    assert!(waits[4] <= 1_000, "a new failure starts over: {waits:?}");
}
