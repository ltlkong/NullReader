use axum::http::StatusCode;
use nr_shared::model::{CountryChoice, LiveState, TaskResult};
use uuid::Uuid;

use super::*;

fn spec() -> TaskSpec {
    TaskSpec {
        id: Uuid::from_u128(7),
        type_spec: nr_shared::model::TaskTypeSpec::Scrape,
        parent: None,
        url: "https://a.example/p".into(),
        original_url: "https://a.example/p".into(),
        origin: "https://a.example".into(),
        formats: Vec::new(),
        country: "US".into(),
        country_chosen: CountryChoice::Default,
        actions: Vec::new(),
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: 60_000,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: 0,
        reply_to: None,
    }
}

fn row(state: Stored) -> StoredTask {
    StoredTask {
        spec: spec(),
        state,
        plan: None,
        attempts: Vec::new(),
        given_up: Vec::new(),
        parses: Vec::new(),
        finished_at_ms: None,
    }
}

fn finished() -> Stored {
    Stored::Finished(Box::new(TaskResult::Success {
        task_id: spec().id,
        artifacts: Vec::new(),
        scraper: None,
        total_ms: 1,
        pages: Vec::new(),
        not_made: Vec::new(),
    }))
}

fn unreached() -> Result<(), BusError> {
    Err(BusError::Unreached("connection refused".into()))
}

#[test]
fn valkey_not_read_is_the_error_unless_the_row_is_finished() {
    let record = stored(Some(row(finished())), unreached()).unwrap().unwrap();
    assert_eq!(record.status, TaskStatus::Success, "the finished row");
    for open in [Some(row(Stored::Todo)), None] {
        let err = stored(open, unreached()).unwrap_err();
        assert_eq!(err.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(err.code, "dependency_unavailable");
    }
}

#[test]
fn a_task_valkey_no_longer_has_is_its_row_or_none() {
    let record = stored(Some(row(Stored::Todo)), Ok(())).unwrap().unwrap();
    assert_eq!(
        record.status,
        TaskStatus::Running,
        "lost: held todo, and no longer waiting to be planned"
    );
    assert!(stored(None, Ok(())).unwrap().is_none(), "no such task");
}

#[test]
fn live_data_without_a_status_is_an_error_not_todo() {
    let snapshot = |status| TaskSnapshot {
        leader: None,
        replied: None,
        followers: Vec::new(),
        spec: spec(),
        status,
        plan: None,
        planned: 0,
        ends: 0,
        result: None,
        attempts: Vec::new(),
        given_up: Vec::new(),
        late: None,
        winner: None,
        parses: Vec::new(),
        deadline_passed: false,
        traffic_bytes: 0,
        child_ends: Vec::new(),
        parent_state: None,
    };
    let record = TaskRecord::live(snapshot(Some(LiveState::Running)), Vec::new()).unwrap();
    assert_eq!(record.status, TaskStatus::Running);
    let errors = nr_testing::logs::errors();
    let err = TaskRecord::live(snapshot(None), Vec::new()).unwrap_err();
    assert_eq!(err.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(err.task_id, Some(spec().id));
    assert!(errors.said(&["holds no status"]), "{:?}", errors.lines());
}

/// A parse's record, of step 1 by `parser`; one of a parse still out has none.
fn parse(parser: &str, record: bool) -> nr_shared::tasks::Parse {
    let spec = nr_shared::model::ParseSpec {
        task_id: spec().id,
        step_id: 1,
        parser: parser.into(),
        content: nr_testing::formats::PAGE,
        url: spec().url,
        storage_key: "a/20260101/doc".into(),
        charset: None,
        formats: Vec::new(),
        deadline_at_ms: spec().deadline_at_ms,
        snapshots: Vec::new(),
    };
    let record = record.then(|| ParseRecord {
        step_id: 1,
        parser: parser.into(),
        instance: Some(format!("{parser}-1")),
        artifacts: Vec::new(),
        duration_ms: Some(5),
        failure: None,
    });
    nr_shared::tasks::Parse { spec, record }
}

#[test]
fn a_parse_is_in_the_record_once_it_has_one_live_or_stored() {
    let snapshot = TaskSnapshot {
        leader: None,
        replied: None,
        followers: Vec::new(),
        spec: spec(),
        status: Some(LiveState::Running),
        plan: None,
        planned: 1,
        ends: 1,
        result: None,
        attempts: Vec::new(),
        given_up: Vec::new(),
        late: None,
        winner: Some(1),
        parses: vec![parse("parser-a", true), parse("parser-b", false)],
        deadline_passed: false,
        traffic_bytes: 0,
        child_ends: Vec::new(),
        parent_state: None,
    };
    let live = TaskRecord::live(snapshot, Vec::new()).unwrap();
    let parsers: Vec<&str> = live.parses.iter().map(|p| p.parser.as_str()).collect();
    assert_eq!(parsers, ["parser-a"], "the parse still out has no record");

    let mut row = row(finished());
    row.parses = live.parses.clone();
    let stored = TaskRecord::stored(row);
    assert_eq!(stored.parses.len(), 1);
    assert_eq!(stored.parses[0].instance.as_deref(), Some("parser-a-1"));
}
