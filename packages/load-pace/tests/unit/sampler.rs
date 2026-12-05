//! The sampler, on a paused runtime.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use crate::{Machine, Sampler};

/// A sampler on a given machine of `cores` cores.
fn on(cores: usize) -> Sampler {
    Sampler::on(Machine::of(8 << 30, cores)).expect("a given machine is not read")
}

#[tokio::test(start_paused = true)]
async fn it_reads_once_a_second() {
    let sampler = Sampler::start().unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let count = asked.clone();
    sampler.add_reading(move || {
        count.fetch_add(1, Ordering::Relaxed);
        None
    });
    tokio::time::sleep(Duration::from_millis(10_500)).await;
    assert_eq!(asked.load(Ordering::Relaxed), 10);
}

#[tokio::test(start_paused = true)]
async fn capacities_start_at_the_cores_within_their_ceiling() {
    let sampler = on(4);
    assert_eq!(sampler.cores(), 4);
    assert_eq!(sampler.capacity().current(), 4);
    assert_eq!(sampler.capacity_within(2).current(), 2);
    let read = Sampler::start().unwrap();
    assert_eq!(
        read.capacity().current(),
        read.cores(),
        "a machine read too"
    );
}

#[tokio::test(start_paused = true)]
async fn on_a_given_machine_a_capacity_used_whole_and_in_time_grows() {
    let sampler = on(10);
    let capacity = sampler.capacity();
    let places: Vec<_> = taken(&capacity, 10).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert_eq!(capacity.current(), 20, "doubled: nothing ran late");
    drop(places);
}

/// `n` places of `capacity`, taken.
async fn taken(capacity: &crate::Capacity, n: usize) -> Vec<crate::Place> {
    let mut places = Vec::with_capacity(n);
    for _ in 0..n {
        places.push(capacity.place().await);
    }
    places
}

#[tokio::test(start_paused = true)]
async fn what_runs_late_takes_capacity_away() {
    let sampler = on(8);
    let late = Arc::new(AtomicU64::new(0));
    let reading = late.clone();
    sampler.add_reading(move || Some(Duration::from_millis(reading.load(Ordering::Relaxed))));
    let capacity = sampler.capacity_within(1000);
    assert_eq!(capacity.current(), 8);
    let mut changes = capacity.changes();
    late.store(1000, Ordering::Relaxed);
    tokio::time::sleep(Duration::from_millis(30_500)).await;
    assert_eq!(capacity.current(), 1, "a tenth a second, down to one");
    assert!(changes.has_changed().unwrap(), "the change is told");
    assert_eq!(*changes.borrow_and_update(), 1);
}

#[tokio::test(start_paused = true)]
async fn instrumented_work_is_run() {
    let sampler = Sampler::start().unwrap();
    let capacity = sampler.capacity();
    let place = capacity.place().await;
    assert_eq!(capacity.instrument(async { 7 }).await, 7);
    drop(place);
    assert_eq!(capacity.free(), capacity.current());
}
