use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::memory::MemoryTimetableStore;
use super::{Failed, Taking, TimetableStore, run};
use crate::stores::BusError;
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
        Taking::Once,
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

/// A held entry stays in the timetable while it runs: done, it leaves; cut short (its runner
/// stopped mid-run), it runs again in another runner when its hold ends.
#[tokio::test(start_paused = true)]
async fn a_held_entry_cut_short_runs_again_when_its_hold_ends() {
    const LEASE: u64 = 60_000;
    let timetable = Arc::new(MemoryTimetableStore::default());
    let dyn_timetable: Arc<dyn TimetableStore> = timetable.clone();
    dyn_timetable.schedule(&1u32, BASE).await.unwrap();
    dyn_timetable.schedule(&2u32, BASE).await.unwrap();
    let start = tokio::time::Instant::now();
    // The two runners read one time, as two processes read the wall clock.
    let clock = Clock::simulated(BASE);
    let held = |hangs: bool, ran: Ran| {
        let timetable: Arc<dyn TimetableStore> = timetable.clone();
        tokio::spawn(run(
            timetable,
            clock,
            Taking::Held { lease_ms: LEASE },
            Vec::<u32>::new(),
            CancellationToken::new(),
            move |entry: u32, now: u64| {
                ran.lock().unwrap().push((entry, now));
                let hang = hangs && entry == 1;
                async move {
                    if hang {
                        std::future::pending::<()>().await;
                    }
                    Ok(())
                }
            },
        ))
    };
    let first: Ran = Arc::default();
    let cut_short = held(true, first.clone());
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert_eq!(entries(&first), vec![1, 2]);
    assert_eq!(
        timetable.entries(),
        [("1".to_string(), BASE + LEASE)],
        "the one running held, the one done gone"
    );
    cut_short.abort();
    let second: Ran = Arc::default();
    let _again = held(false, second.clone());
    at(start, LEASE - 1).await;
    assert!(entries(&second).is_empty(), "held until its hold ends");
    at(start, LEASE + 10).await;
    assert_eq!(*second.lock().unwrap(), vec![(1, BASE + LEASE)]);
    assert!(timetable.entries().is_empty(), "done, it left");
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
