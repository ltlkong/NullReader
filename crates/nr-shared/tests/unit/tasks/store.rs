use super::*;
use crate::model::made_up_kinds::light_a;
use crate::model::{CountryChoice, Ended, LiveState, SiteKeys, Step};
use crate::producer::Assignment;

#[test]
fn a_snapshot_carries_the_plan_its_counter_and_the_steps_given_up() {
    let step = |id, offered_at_ms| Step {
        id,
        scraper: light_a(),
        class: crate::model::EngineClass::Light,
        late_after_ms: None,
        proxy: None,
        route: crate::model::Route::New,
        capture_session: false,
        timeout_ms: 1_000,
        offered_at_ms,
        work: Assignment::default(),
    };
    let plan = Plan {
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: None,
        },
        steps: vec![step(0, 100), step(1, 2_000)],
        heard: vec![0],
        late: None,
        planned_at_ms: 90,
        notes: Vec::new(),
        site_actions: None,
    };
    let spec = TaskSpec {
        id: uuid::Uuid::from_u128(7),
        type_spec: crate::model::TaskTypeSpec::Scrape,
        parent: None,
        url: "https://a.example/p".into(),
        original_url: "https://a.example/p".into(),
        origin: "https://a.example".into(),
        formats: vec![crate::model::made_up_formats::TEXT_A.format],
        country: "US".into(),
        country_chosen: CountryChoice::Default,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: 10_000,
        traffic_limit_bytes: crate::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: 0,
        reply_to: None,
    };
    let fields = HashMap::from([
        (
            fields::SPEC.to_string(),
            serde_json::to_string(&spec).unwrap(),
        ),
        (
            fields::PLAN.to_string(),
            serde_json::to_string(&plan).unwrap(),
        ),
        (fields::STATUS.to_string(), "running".to_string()),
        (fields::PLANNED.to_string(), "2".to_string()),
        (
            fields::fail(0),
            serde_json::to_string(&Failure::internal("not taken")).unwrap(),
        ),
    ]);
    let snap = snapshot_of(fields).unwrap().unwrap();
    assert_eq!(snap.planned, 2, "the planner's writes so far");
    let read = snap.plan.unwrap();
    let offered: Vec<u64> = read.steps.iter().map(|s| s.offered_at_ms).collect();
    assert_eq!(offered, vec![100, 2_000], "each step with when it was set");
    assert_eq!(read.heard, vec![0]);
    assert_eq!(snap.status, Some(LiveState::Running));
    assert!(snap.result.is_none() && snap.attempts.is_empty());
    // Step 0's failure without its record: given up, and recorded.
    assert_eq!(
        snap.given_up,
        vec![GivenUpStep {
            step_id: 0,
            failure: Failure::internal("not taken"),
        }]
    );
    assert!(snapshot_of(HashMap::new()).unwrap().is_none());
}

#[test]
fn a_task_never_planned_reads_its_counter_as_none() {
    let spec = TaskSpec {
        id: uuid::Uuid::from_u128(8),
        type_spec: crate::model::TaskTypeSpec::Scrape,
        parent: None,
        url: "https://a.example/p".into(),
        original_url: "https://a.example/p".into(),
        origin: "https://a.example".into(),
        formats: vec![crate::model::made_up_formats::TEXT_A.format],
        country: "US".into(),
        country_chosen: CountryChoice::Default,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: 10_000,
        traffic_limit_bytes: crate::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: 0,
        reply_to: None,
    };
    let fields = HashMap::from([(
        fields::SPEC.to_string(),
        serde_json::to_string(&spec).unwrap(),
    )]);
    let snap = snapshot_of(fields).unwrap().unwrap();
    assert_eq!((snap.planned, snap.plan.is_none()), (0, true));
}

#[test]
fn a_field_that_does_not_read_is_the_error_naming_it_never_left_out() {
    let spec = TaskSpec {
        id: uuid::Uuid::from_u128(9),
        type_spec: crate::model::TaskTypeSpec::Scrape,
        parent: None,
        url: "https://a.example/p".into(),
        original_url: "https://a.example/p".into(),
        origin: "https://a.example".into(),
        formats: vec![crate::model::made_up_formats::TEXT_A.format],
        country: "US".into(),
        country_chosen: CountryChoice::Default,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: 10_000,
        traffic_limit_bytes: crate::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: 0,
        reply_to: None,
    };
    let with = |name: String, value: &str| {
        HashMap::from([
            (
                fields::SPEC.to_string(),
                serde_json::to_string(&spec).unwrap(),
            ),
            (name, value.to_string()),
        ])
    };
    for (name, value) in [
        (fields::attempt(0), "{not an record"),
        (fields::STATUS.to_string(), "half-done"),
        (fields::PLANNED.to_string(), "two"),
        (fields::ENDS.to_string(), "-1"),
        (fields::LATE.to_string(), "first"),
        (fields::WINNER.to_string(), "the first"),
        (fields::parse("text"), "{not a parse"),
        (fields::child_end(1), "{not an end"),
        (format!("{}one", fields::CHILD_END), "{}"),
    ] {
        let why = snapshot_of(with(name.clone(), value))
            .unwrap_err()
            .to_string();
        assert!(why.starts_with(&format!("{name}: ")), "{why}");
    }
}

#[test]
fn a_snapshot_carries_the_win_its_parses_and_their_records() {
    use crate::model::made_up_formats::{PAGE, TEXT_A, TEXT_B};

    let spec = TaskSpec {
        id: uuid::Uuid::from_u128(10),
        type_spec: crate::model::TaskTypeSpec::Scrape,
        parent: None,
        url: "https://a.example/p".into(),
        original_url: "https://a.example/p".into(),
        origin: "https://a.example".into(),
        formats: vec![TEXT_A.format, TEXT_B.format],
        country: "US".into(),
        country_chosen: CountryChoice::Default,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: 10_000,
        traffic_limit_bytes: crate::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: 0,
        reply_to: None,
    };
    let parse = |parser: &str, format| ParseSpec {
        task_id: spec.id,
        step_id: 1,
        parser: parser.to_string(),
        content: PAGE,
        url: spec.url.clone(),
        storage_key: "doc".into(),
        charset: Some("utf-8".into()),
        formats: vec![format],
        deadline_at_ms: spec.deadline_at_ms,
        snapshots: Vec::new(),
    };
    let record = ParseRecord {
        step_id: 1,
        parser: "a".into(),
        instance: Some("parser-1".into()),
        artifacts: Vec::new(),
        duration_ms: Some(5),
        failure: Some(Failure::internal("no text")),
    };
    let fields = HashMap::from([
        (
            fields::SPEC.to_string(),
            serde_json::to_string(&spec).unwrap(),
        ),
        (fields::ENDS.to_string(), "3".to_string()),
        (fields::WINNER.to_string(), "1".to_string()),
        (fields::DEADLINE.to_string(), "1".to_string()),
        (fields::TRAFFIC.to_string(), "2048".to_string()),
        (
            fields::parse("b"),
            serde_json::to_string(&parse("b", TEXT_B.format)).unwrap(),
        ),
        (
            fields::parse("a"),
            serde_json::to_string(&parse("a", TEXT_A.format)).unwrap(),
        ),
        (fields::parsed("a"), serde_json::to_string(&record).unwrap()),
        (fields::parse_item("a"), "the backend's own".to_string()),
    ]);
    let snap = snapshot_of(fields).unwrap().unwrap();
    assert_eq!(
        snap.counters(),
        Counters {
            planned: 0,
            ends: 3
        }
    );
    assert_eq!(snap.winner, Some(1));
    assert!(snap.deadline_passed);
    assert_eq!(snap.traffic_bytes, 2048);
    let parsers: Vec<&str> = snap.parses.iter().map(|p| p.spec.parser.as_str()).collect();
    assert_eq!(parsers, vec!["a", "b"], "by step and parser type");
    let failure = snap.parses[0]
        .record
        .as_ref()
        .and_then(|r| r.failure.clone());
    assert_eq!(failure, Some(Failure::internal("no text")));
    assert!(snap.parses[1].record.is_none(), "b has not recorded");
}

#[test]
fn a_parent_reads_its_childrens_ends_in_the_order_they_came() {
    let spec = super::super::items::sample::spec(10_000);
    let end = |n: u128, status| ChildEnd {
        task_id: uuid::Uuid::from_u128(n),
        url: format!("https://a.example/{n}"),
        replied_url: None,
        status,
        artifacts: Vec::new(),
        error: None,
        traffic_bytes: 10,
    };
    let (first, second) = (end(2, Ended::Success), end(1, Ended::Failed));
    let fields = HashMap::from([
        (
            fields::SPEC.to_string(),
            serde_json::to_string(&spec).unwrap(),
        ),
        (fields::CHILDREN_ENDED.to_string(), "11".to_string()),
        (
            fields::child_end(11),
            serde_json::to_string(&second).unwrap(),
        ),
        (
            fields::child_end(10),
            serde_json::to_string(&first).unwrap(),
        ),
        (
            fields::PARENT_STATE.to_string(),
            r#"{"turn":2}"#.to_string(),
        ),
    ]);
    let snap = snapshot_of(fields).unwrap().unwrap();
    assert_eq!(
        snap.child_ends,
        [first, second],
        "by their number, not the field order"
    );
    assert_eq!(snap.parent_state.as_deref(), Some(r#"{"turn":2}"#));
}

#[test]
fn a_snapshot_names_its_leader_or_its_followers() {
    let spec = serde_json::to_string(&super::super::items::sample::spec(10_000)).unwrap();
    let (a, b, leader) = (
        uuid::Uuid::from_u128(9),
        uuid::Uuid::from_u128(8),
        uuid::Uuid::from_u128(1),
    );
    let led = snapshot_of(HashMap::from([
        (fields::SPEC.to_string(), spec.clone()),
        (fields::STATUS.to_string(), "running".to_string()),
        (fields::follower(a), "1500".to_string()),
        (fields::follower(b), "1700".to_string()),
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(led.leader, None);
    assert_eq!(
        led.followers,
        [
            Follower {
                id: b,
                created_at_ms: 1_700
            },
            Follower {
                id: a,
                created_at_ms: 1_500
            }
        ],
        "by id"
    );
    let follows = snapshot_of(HashMap::from([
        (fields::SPEC.to_string(), spec.clone()),
        (fields::STATUS.to_string(), "todo".to_string()),
        (fields::LEADER.to_string(), leader.to_string()),
        (fields::LEADER_DEADLINE.to_string(), "8000".to_string()),
    ]))
    .unwrap()
    .unwrap();
    assert_eq!(
        (follows.leader, follows.followers.is_empty()),
        (Some(leader), true)
    );
    assert_eq!(follows.spec.deadline_at_ms, 8_000, "its leader's deadline");
    let err = snapshot_of(HashMap::from([
        (fields::SPEC.to_string(), spec),
        (fields::LEADER_DEADLINE.to_string(), "soon".to_string()),
    ]))
    .unwrap_err()
    .to_string();
    assert!(err.contains(fields::LEADER_DEADLINE), "{err}");
}
