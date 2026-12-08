//! The sampler, on a paused runtime.

use std::time::Duration;

use crate::{Machine, Sampler};

/// A sampler on a given machine of `cores` cores.
fn on(cores: usize) -> Sampler {
    Machine::of(8 << 30, cores)
        .sampler()
        .expect("a given machine is not read")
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
async fn instrumented_work_is_run() {
    let sampler = Sampler::start().unwrap();
    let capacity = sampler.capacity();
    let place = capacity.place().await;
    assert_eq!(capacity.instrument(async { 7 }).await, 7);
    drop(place);
    assert_eq!(capacity.free(), capacity.current());
}
