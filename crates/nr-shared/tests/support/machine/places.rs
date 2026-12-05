//! A capacity of a given number of places, for tests whose result depends on how many pieces of
//! work run at once.

#![allow(
    unreachable_pub,
    reason = "compiled here and as a public module of nr-testing, which other crates' tests use"
)]

use nr_shared::machine::{Capacity, Machine};

/// `n` places (at least one), whatever machine the test runs on.
pub fn places(n: usize) -> Capacity {
    Machine::of(1 << 30, n)
        .sampler()
        .expect("a given machine is not read")
        .capacity_within(n)
}
