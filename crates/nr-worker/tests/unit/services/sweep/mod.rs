use super::*;

#[test]
fn a_task_whose_live_data_is_gone_names_nothing_it_waited_on() {
    let failure = gone();
    assert_eq!(failure.reason, FailureReason::Timeout);
    assert_eq!(
        failure.waited_on, None,
        "unknown: it went with the live data"
    );
}

#[test]
fn a_task_whose_live_data_is_gone_is_said_unfinished_for_as_long_as_the_sweep_waits() {
    assert_eq!(
        gone().message,
        format!(
            "not finished {UNFINISHED_AFTER_MS} ms after its deadline, and its live data is gone"
        )
    );
}
