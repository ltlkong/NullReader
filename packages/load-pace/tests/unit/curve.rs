//! The curve, on samples.

use std::time::Duration;

use crate::{MOST_FALL, Pace, Sample, TARGET};

fn late(ms: u64) -> Sample {
    Sample {
        late: Duration::from_millis(ms),
        ..Sample::default()
    }
}

/// `pace` after `seconds` seconds of `sample`, used whole each one.
fn used(mut pace: Pace, sample: &Sample, seconds: usize) -> Pace {
    for _ in 0..seconds {
        pace = pace.next(sample, pace.capacity());
    }
    pace
}

#[test]
fn it_starts_at_what_it_is_given_within_its_ceiling() {
    assert_eq!(Pace::starting(8, None).capacity(), 8);
    assert_eq!(Pace::starting(8, Some(3)).capacity(), 3);
    assert_eq!(Pace::starting(0, None).capacity(), 1, "at least one");
    assert_eq!(
        Pace::starting(8, Some(0)).capacity(),
        1,
        "a ceiling under one is one"
    );
}

#[test]
fn used_with_nothing_late_it_doubles_each_second() {
    let pace = used(Pace::starting(15, None), &late(0), 5);
    // 15 × 2⁵
    assert_eq!(pace.capacity(), 480);
}

#[test]
fn nearer_its_target_it_grows_slower() {
    // A quarter more at half the target, 4% at four fifths of it.
    let at = |ms| {
        let mut pace = Pace::starting(100, None);
        for _ in 0..60 {
            pace = pace.next(&late(ms), 0);
        }
        pace.next(&late(ms), pace.capacity()).capacity()
    };
    assert_eq!(at(25), 125);
    assert_eq!(at(40), 104);
}

#[test]
fn a_late_second_stops_its_growth_at_once() {
    // Nothing smoothed yet, but this second ran past the target.
    let pace = Pace::starting(100, None).next(&late(80), 100);
    assert_eq!(pace.capacity(), 100);
}

#[test]
fn idle_it_does_not_grow() {
    let pace = Pace::starting(8, None);
    assert_eq!(pace.next(&late(0), 3).capacity(), 8);
}

#[test]
fn at_its_target_it_stands() {
    let mut pace = Pace::starting(100, None);
    // The smoothed lateness reaches the target, then holds there.
    for _ in 0..60 {
        pace = pace.next(&late(50), pace.capacity());
    }
    let before = pace.capacity();
    pace = used(pace, &late(50), 10);
    assert!(
        pace.capacity().abs_diff(before) <= 1,
        "{before} → {}",
        pace.capacity()
    );
}

#[test]
fn past_its_target_it_falls_at_most_a_tenth_a_second() {
    let mut pace = Pace::starting(100, None);
    for _ in 0..30 {
        pace = pace.next(&late(1000), pace.capacity());
    }
    // Wholly late: 100 × 0.9³⁰ at the least.
    assert!(pace.capacity() >= 4, "{}", pace.capacity());
    assert!(pace.capacity() < 10, "{}", pace.capacity());
    let next = pace.next(&late(1000), pace.capacity());
    assert!(next.capacity() as f64 >= (pace.capacity() as f64 * (1.0 - MOST_FALL)).floor());
}

#[test]
fn one_late_second_is_smoothed() {
    let pace = Pace::starting(100, None).next(&late(100), 100);
    assert!(pace.smoothed() < TARGET, "{:?}", pace.smoothed());
    assert!(
        pace.capacity() >= 100,
        "it does not fall on one late second"
    );
}

#[test]
fn memory_short_takes_the_whole_step_down_at_once() {
    let short = Sample {
        memory_free: Some(0.05),
        ..Sample::default()
    };
    assert_eq!(Pace::starting(100, None).next(&short, 100).capacity(), 90);
    let enough = Sample {
        memory_free: Some(0.5),
        ..Sample::default()
    };
    assert_eq!(Pace::starting(100, None).next(&enough, 100).capacity(), 200);
}

#[test]
fn the_container_s_cpu_used_up_counts_as_work_late() {
    let busy = Sample {
        cpu: Some(0.95),
        ..Sample::default()
    };
    let pace = used(Pace::starting(100, None), &busy, 10);
    assert!(pace.capacity() < 100, "{}", pace.capacity());
    let room = Sample {
        cpu: Some(0.5),
        ..Sample::default()
    };
    assert_eq!(Pace::starting(100, None).next(&room, 100).capacity(), 200);
}

#[test]
fn it_never_falls_below_one_nor_rises_past_its_ceiling() {
    assert_eq!(used(Pace::starting(3, None), &late(1000), 60).capacity(), 1);
    assert_eq!(used(Pace::starting(3, Some(5)), &late(0), 60).capacity(), 5);
}

#[test]
fn a_small_capacity_grows_too() {
    assert_eq!(used(Pace::starting(1, None), &late(0), 1).capacity(), 2);
    assert_eq!(used(Pace::starting(1, None), &late(0), 3).capacity(), 8);
}
