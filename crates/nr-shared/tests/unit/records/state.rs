use super::*;

#[test]
fn a_task_is_finished_only_once_its_row_holds_its_end() {
    for live in [
        None,
        Some(LiveState::Todo),
        Some(LiveState::Running),
        Some(LiveState::Ending),
    ] {
        assert_eq!(
            status(Some(Ended::Success), live),
            TaskStatus::Success,
            "{live:?}"
        );
        assert_eq!(
            status(Some(Ended::Failed), live),
            TaskStatus::Failed,
            "{live:?}"
        );
    }
}

#[test]
fn an_open_row_is_todo_while_the_task_store_holds_it_made_and_running_otherwise() {
    assert_eq!(status(None, Some(LiveState::Todo)), TaskStatus::Todo);
    assert_eq!(status(None, Some(LiveState::Running)), TaskStatus::Running);
    assert_eq!(
        status(None, Some(LiveState::Ending)),
        TaskStatus::Running,
        "set to end, its end not in Postgres yet"
    );
    assert_eq!(
        status(None, None),
        TaskStatus::Running,
        "lost: the sweep will end it"
    );
}
