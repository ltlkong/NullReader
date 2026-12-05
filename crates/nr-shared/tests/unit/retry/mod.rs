use super::*;

#[test]
fn waits_double_up_to_the_most_each_jittered_by_up_to_half() {
    let mut backoff = Backoff::new(Duration::from_millis(100), Duration::from_millis(500));
    for base in [100, 200, 400, 500, 500] {
        let wait = backoff.next_wait().as_millis() as u64;
        assert!((base / 2..=base).contains(&wait), "{wait} for {base}");
    }
    backoff.reset();
    assert!(backoff.next_wait() <= Duration::from_millis(100));
}

type Boxed = Box<dyn Error + Send + Sync>;

fn unreached_store() -> Boxed {
    Box::new(BusError::Unreached("down".into()))
}

fn refused_store() -> Boxed {
    Box::new(BusError::Refused("no such script".into()))
}

const QUICK: Backoff = Backoff::new(Duration::from_millis(100), Duration::from_secs(1));

#[tokio::test(start_paused = true)]
async fn tries_end_at_their_number_with_the_last_error() {
    let mut tried = 0;
    let got: Result<(), Boxed> = until(QUICK, Bound::Tries(3), "a write", || {
        tried += 1;
        async { Err(refused_store()) }
    })
    .await;
    assert_eq!(tried, 3);
    assert!(!unreached(&*got.unwrap_err()));
}

#[tokio::test(start_paused = true)]
async fn a_try_that_succeeds_ends_the_tries() {
    let mut tried = 0;
    let got: Result<u32, Boxed> = until(QUICK, Bound::Tries(5), "a write", || {
        tried += 1;
        let n = tried;
        async move { if n < 3 { Err(unreached_store()) } else { Ok(n) } }
    })
    .await;
    assert_eq!(got.unwrap(), 3);
}

#[tokio::test(start_paused = true)]
async fn no_try_is_waited_for_past_the_bound() {
    let clock = Clock::simulated(1_000);
    let bound = Bound::Before {
        clock,
        at_ms: 1_000 + 2_000,
    };
    let got: Result<(), Boxed> =
        until(QUICK, bound, "a write", || async { Err(unreached_store()) }).await;
    assert!(got.is_err());
    assert!(clock.now_ms() < 3_000, "{}", clock.now_ms());
}

#[tokio::test(start_paused = true)]
async fn tries_until_shutdown_end_at_it() {
    let shutdown = CancellationToken::new();
    let stop = shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        stop.cancel();
    });
    let mut tried = 0;
    let got: Result<(), Boxed> = until(QUICK, Bound::Shutdown(&shutdown), "reaching", || {
        tried += 1;
        async { Err(unreached_store()) }
    })
    .await;
    assert!(got.is_err());
    assert!(tried > 3, "{tried}");
}

#[test]
fn a_store_not_reached_is_told_among_the_causes() {
    #[derive(Debug, thiserror::Error)]
    #[error("writing the record")]
    struct Writing(#[source] BusError);

    assert!(unreached(&Writing(BusError::Unreached("down".into()))));
    assert!(!unreached(&Writing(BusError::Refused("script".into()))));
    assert!(BusError::Unreached("down".into()).is_unreached());
}
