use serde_json::json;
use uuid::Uuid;

use super::*;
use crate::model::made_up_kinds::{heavy_a, light_a};
use crate::model::{
    CheckId, EngineClass, FailureReason, RouteState, SessionRef, SiteKeys, TaskEnd, Timings,
    Verdict,
};

fn spec() -> TaskSpec {
    serde_json::from_value(json!({
        "id": Uuid::nil(), "kind": {"type": "scrape"}, "url": "https://a.example/p",
        "original_url": "https://a.example/p", "origin": "https://a.example", "formats": [],
        "country": "US", "country_chosen": {"by": "default"}, "deadline_at_ms": 60_000,
        "traffic_limit_bytes": 67_108_864, "created_at_ms": 1_000,
    }))
    .unwrap()
}

fn report(id: u16, kind: ScraperKind, failure: Option<Failure>) -> StepRecord {
    StepRecord {
        notes: Vec::new(),
        task_id: Uuid::nil(),
        step_id: id,
        scraper: kind,
        instance: String::new(),
        claimed_at_ms: 1_100,
        url: "https://a.example/p".into(),
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: None,
        },
        proxy_id: None,
        site_token: None,
        state: RouteState::New,
        identity: None,
        http_status: None,
        verdict: None,
        failure,
        timings: Timings::default(),
        bytes: 0,
        traffic_bytes: 0,
        page_opened: false,
        passed_check: None,
        stopped_on: None,
        artifacts: Vec::new(),
        document: None,
        requests: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        late: None,
        served_from: None,
    }
}

#[test]
fn each_step_is_told_with_the_session_its_plan_gave_it() {
    let plan: Plan = serde_json::from_value(json!({
        "site": {"origin": "https://a.example", "template": "t1"},
        "steps": [
            {"id": 0, "kind": "light-a", "class": "light", "capture_session": false, "timeout_ms": 1,
             "route": {"state": "session", "storage_key": "s/a", "kind": "heavy-a",
                       "created_at_ms": 100, "expires_at_ms": 3_600_000},
             "proxy": {"id": "isp-1", "kind": "isp", "url": "http://isp-1:1",
                       "place": {"country": "DE", "timezone": null, "location": null}},
             "work": {"own": [], "conversions": []}},
            {"id": 1, "kind": "heavy-a", "class": "heavy", "proxy": null, "route": {"state": "new"},
             "capture_session": true, "timeout_ms": 1,
             "work": {"own": [], "conversions": []}},
        ],
    }))
    .unwrap();
    let mut light = report(
        0,
        light_a(),
        Some(Failure::new(FailureReason::SessionExpired, "x")),
    );
    light.state = RouteState::Session;
    let mut heavy = report(1, heavy_a(), None);
    heavy.http_status = Some(200);
    heavy.verdict = Some(Verdict::whole());
    heavy.claimed_at_ms = 2_000;
    // Had its page once its document was first ready, not once the walk and its actions on it
    // were done.
    heavy.timings.ttfb_ms = Some(8_500);
    heavy.timings.hold_ms = Some(20_000);
    heavy.timings.ready_ms = Some(9_000);
    // Its first document was a check it got past.
    heavy.passed_check = Some(CheckId::from_static("passes-by-itself"));
    heavy.session_captured = Some(SessionRef {
        storage_key: "s/b".into(),
        scraper: heavy_a(),
        created_at_ms: 11_000,
        expires_at_ms: 3_600_000,
        proven: false,
    });
    let held = TaskResult::Success {
        task_id: Uuid::nil(),
        artifacts: Vec::new(),
        scraper: Some(heavy_a()),
        total_ms: 12_000,
        pages: Vec::new(),
        not_made: Vec::new(),
        results: Vec::new(),
        served_from: None,
    };
    // Told in step-id order, whatever order they reported in.
    let ended = TaskEnded::of(
        &spec(),
        Some(&plan),
        &[heavy, light.clone()],
        Some(1),
        &held,
    )
    .unwrap();
    assert_eq!(
        (ended.country.as_str(), ended.created_at_ms, ended.total_ms),
        ("US", 1_000, 12_000)
    );
    assert_eq!(ended.winner().map(|s| s.step_id), Some(1));
    assert_eq!(ended.status, Ended::Success);
    assert_eq!(
        ended.steps,
        [
            EndedStep {
                step_id: 0,
                scraper: light_a(),
                class: EngineClass::Light,
                claimed_at_ms: 1_100,
                whole: false,
                failure: light.failure.clone(),
                session: Some(EndedSession {
                    session: SessionRef {
                        storage_key: "s/a".into(),
                        scraper: heavy_a(),
                        created_at_ms: 100,
                        expires_at_ms: 3_600_000,
                        proven: false,
                    },
                    country: Some(Country::from_static("DE")),
                }),
                state: RouteState::Session,
                passed_check: None,
                captured: None,
            },
            EndedStep {
                step_id: 1,
                scraper: heavy_a(),
                class: EngineClass::Heavy,
                claimed_at_ms: 2_000,
                whole: true,
                failure: None,
                session: None,
                state: RouteState::New,
                passed_check: Some(CheckId::from_static("passes-by-itself")),
                captured: Some(heavy_a()),
            },
        ]
    );
    // Its plan lost with its live data: no step it holds is told.
    let lost = TaskEnded::of(&spec(), None, &[light], Some(1), &held).unwrap();
    assert!(lost.steps.is_empty(), "no step it knows of");
    assert_eq!(lost.winner(), None);
    assert_eq!(ended.ended, None);
}

#[test]
fn a_failed_task_says_why_it_ended() {
    let refused = Failure::new(FailureReason::Blocked, "no route is left");
    let held = |ended: TaskEnd| TaskResult::Failed {
        task_id: Uuid::nil(),
        total_ms: 12_000,
        cause: refused.clone(),
        ended,
        results: Vec::new(),
    };
    let to_the_end = TaskEnd::Refused { scraper: heavy_a() };
    let ended = TaskEnded::of(&spec(), None, &[], None, &held(to_the_end.clone())).unwrap();
    assert_eq!(ended.status, Ended::Failed);
    assert_eq!(ended.ended, Some(to_the_end));
    let ended = TaskEnded::of(&spec(), None, &[], None, &held(TaskEnd::NoRoute)).unwrap();
    assert_eq!(ended.ended, Some(TaskEnd::NoRoute));
}

#[test]
fn a_task_with_no_address_announces_no_end() {
    let mut parse = spec();
    (parse.url, parse.original_url, parse.origin) = (None, None, None);
    let held = TaskResult::Success {
        task_id: Uuid::nil(),
        total_ms: 12_000,
        artifacts: Vec::new(),
        scraper: None,
        pages: Vec::new(),
        not_made: Vec::new(),
        results: Vec::new(),
        served_from: None,
    };
    assert_eq!(TaskEnded::of(&parse, None, &[], None, &held), None);
}
