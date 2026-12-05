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
