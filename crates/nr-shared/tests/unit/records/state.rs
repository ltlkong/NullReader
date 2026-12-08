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

/// Where `read` answers a task from, Valkey's read being `live` (open when `true`) and its row
/// `row` (finished when `true`).
fn read_from(
    live: Result<Option<bool>, BusError>,
    row: Option<bool>,
) -> Result<Option<Read<bool, bool>>, Error> {
    futures::executor::block_on(read(
        live,
        |open| *open,
        || async move { Ok(row) },
        |finished| *finished,
    ))
}

fn unreached() -> Result<Option<bool>, BusError> {
    Err(BusError::Unreached("connection refused".into()))
}

#[test]
fn an_open_task_is_read_from_valkey_alone() {
    assert!(matches!(
        read_from(Ok(Some(true)), Some(true)),
        Ok(Some(Read::Live(true)))
    ));
}

#[test]
fn a_finished_row_is_the_answer_whatever_valkey_holds() {
    for live in [Ok(Some(false)), Ok(None), unreached()] {
        assert!(matches!(
            read_from(live, Some(true)),
            Ok(Some(Read::Stored(true)))
        ));
    }
}

#[test]
fn a_task_set_to_end_its_row_open_is_read_from_valkey() {
    for row in [Some(false), None] {
        assert!(matches!(
            read_from(Ok(Some(false)), row),
            Ok(Some(Read::Live(false)))
        ));
    }
}

#[test]
fn a_task_valkey_no_longer_has_is_its_row_or_none() {
    assert!(matches!(
        read_from(Ok(None), Some(false)),
        Ok(Some(Read::Stored(false)))
    ));
    assert!(
        matches!(read_from(Ok(None), None), Ok(None)),
        "no such task"
    );
}

#[test]
fn valkey_not_read_is_the_error_unless_the_row_is_finished() {
    for row in [Some(false), None] {
        assert!(matches!(read_from(unreached(), row), Err(Error::Store(_))));
    }
}
