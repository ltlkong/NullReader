use super::*;
use nr_testing::kinds::light_a;

fn job(proxy: serde_json::Value) -> ScrapeJob {
    serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 1, "delivers": "page", "loads": "whole",
        "url": "https://a.com/", "site": {"origin": "https://a.com", "template": null}, "proxy": proxy, "route": {"state": "new"}, "capture_session": false,
        "actions": [], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap()
}

#[test]
fn local_seed_is_reported_but_direct() {
    let job = job(serde_json::json!({"id": "local", "kind": "local", "url": null}));
    let draft = Draft::default();
    let at = draft.attempt(&job);
    assert!(!at.used_proxy && at.exit_seed);
    let runner = Runner {
        scraper: light_a(),
        instance: "scraper-light-a-1".into(),
    };
    let record = draft.into_record(&job, &runner, 5, None, Duration::ZERO);
    assert_eq!(record.proxy_id.as_deref(), Some("local"));
    assert!(!record.sticky_session);
    assert_eq!(
        (record.instance.as_str(), record.claimed_at_ms),
        ("scraper-light-a-1", 5)
    );
}

#[test]
fn a_fetch_through_a_seed_out_of_time_is_a_timeout_waiting_on_the_site() {
    let job = job(serde_json::json!({"id": "isp-1", "kind": "isp", "url": "http://isp:3128"}));
    let draft = Draft {
        phase: Phase::Fetching,
        ..Draft::default()
    };
    let at = draft.attempt(&job);
    assert!(at.used_proxy && at.exit_seed);
    let f = draft.deadline_failure(&job, &runner());
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Site))
    );
}

#[test]
fn a_failure_keeps_no_proxy_address() {
    let job = job(serde_json::json!({
        "id": "res", "kind": "rotating", "url": "http://u-session-tok:pw@gw.example:7000"
    }));
    let runner = Runner {
        scraper: light_a(),
        instance: "i".into(),
    };
    let failure = Failure::new(
        FailureReason::ProxyConnect,
        "CONNECT through http://u-session-tok:pw@gw.example:7000 refused",
    );
    let record = Draft::default().into_record(&job, &runner, 1, Some(failure), Duration::ZERO);
    assert!(record.sticky_session, "a token of its own");
    assert_eq!(
        record.failure.unwrap().message,
        "CONNECT through http://***@[proxy] refused"
    );
}

#[test]
fn a_failed_step_reports_neither_its_artifacts_nor_its_document() {
    let job = job(serde_json::Value::Null);
    let stored = |format: &'static str, key: &str| Artifact {
        format: nr_shared::model::Format::from_static(format),
        storage_key: key.into(),
        size: 3,
        content_type: "text/html".into(),
    };
    let draft = || Draft {
        artifacts: vec![stored("doc-a", "a/1/doc-a.html")],
        document: Some(StoredDocument {
            content: nr_shared::model::ContentKind::from_static("page-a"),
            storage_key: "a/1/doc-a.html".into(),
            size: 3,
            charset: None,
            snapshots: Vec::new(),
        }),
        ..Draft::default()
    };
    let record = draft().into_record(&job, &runner(), 1, None, Duration::ZERO);
    assert_eq!(record.artifacts.len(), 1);
    assert!(record.document.is_some());
    let failure = Failure::new(FailureReason::Storage, "store failed");
    let record = draft().into_record(&job, &runner(), 1, Some(failure), Duration::ZERO);
    assert!(record.artifacts.is_empty() && record.document.is_none());
}

fn runner() -> Runner {
    Runner {
        scraper: light_a(),
        instance: "i".into(),
    }
}

#[test]
fn what_a_deadline_waited_on_follows_the_phase() {
    let job = job(serde_json::Value::Null);
    let mut draft = Draft::default();
    let f = draft.deadline_failure(&job, &runner());
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (
            FailureReason::Timeout,
            Some(&WaitedOn::Step { scraper: light_a() })
        )
    );
    draft.phase = Phase::Finishing;
    let f = draft.deadline_failure(&job, &runner());
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Storage))
    );
    draft.phase = Phase::Downloading;
    draft.http_status = Some(200);
    let f = draft.deadline_failure(&job, &runner());
    assert_eq!(f.reason, FailureReason::Timeout);
}

#[test]
fn a_page_getting_ready_at_the_deadline_is_not_the_proxys() {
    let job = job(serde_json::json!({"id": "isp-1", "kind": "isp", "url": "http://isp:3128"}));
    let draft = Draft {
        phase: Phase::Fetching,
        ..Draft::default()
    };
    draft.notes.watched(crate::interfaces::PageTimes {
        committed: Some(Duration::from_millis(300)),
        ..Default::default()
    });
    let f = draft.deadline_failure(&job, &runner());
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Site))
    );
}
