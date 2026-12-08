//! A step's count of its exit traffic and the stop it makes.

use futures::FutureExt;

use super::*;

#[test]
fn a_step_is_stopped_as_its_bytes_reach_what_it_was_given_not_before() {
    let traffic = Traffic::new(1_000);
    traffic.cross(600);
    assert!(!traffic.is_spent());
    traffic.cross(399);
    assert!(!traffic.is_spent());
    assert_eq!(traffic.spent().now_or_never(), None);
    traffic.cross(1);
    assert!(traffic.is_spent());
    assert_eq!(
        traffic.spent().now_or_never(),
        Some(1_000),
        "with what it was given"
    );
}

#[test]
fn a_step_given_nothing_is_spent_before_a_byte_crosses() {
    let traffic = Traffic::new(0);
    assert!(traffic.is_spent());
    assert_eq!(traffic.spent().now_or_never(), Some(0));
    assert_eq!(traffic.bytes(), 0);
}

#[test]
fn a_steps_bytes_are_every_piece_that_crossed_its_exit_those_after_its_stop_too() {
    let traffic = Traffic::new(100);
    traffic.cross(30);
    traffic.cross(90);
    traffic.cross(5);
    assert!(traffic.is_spent());
    assert_eq!(traffic.bytes(), 125);
}

#[test]
fn a_count_made_with_no_limit_is_counted_and_never_stopped() {
    let traffic = Traffic::default();
    traffic.cross(u64::MAX / 2);
    traffic.cross(u64::MAX / 2);
    assert!(!traffic.is_spent());
    assert_eq!(traffic.spent().now_or_never(), None);
    assert_eq!(traffic.bytes(), u64::MAX - 1);
}

#[test]
fn clones_share_one_count() {
    let traffic = Traffic::new(10);
    let engine = traffic.clone();
    engine.cross(10);
    assert_eq!(traffic.bytes(), 10);
    assert!(traffic.is_spent());
}

#[test]
fn what_is_left_is_what_it_was_given_less_what_crossed() {
    let traffic = Traffic::new(100);
    assert_eq!(traffic.left(), Some(100));
    traffic.cross(30);
    assert_eq!(traffic.left(), Some(70));
    traffic.cross(90);
    assert_eq!(traffic.left(), Some(0));
    assert_eq!(Traffic::default().left(), None);
}
