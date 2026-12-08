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
    let record = draft.into_record(&job, &runner, 5, None, Instant::now());
    assert_eq!(record.proxy_id.as_deref(), Some("local"));
    assert_eq!(record.site_token, None);
    assert_eq!(
        (record.instance.as_str(), record.claimed_at_ms),
        ("scraper-light-a-1", 5)
    );
}

#[test]
fn a_fetch_through_a_seed_out_of_time_is_a_timeout_waiting_on_the_site() {
    let job = job(serde_json::json!({"id": "isp-1", "kind": "isp", "url": "http://isp:3128"}));
    let draft = fetching();
    let at = draft.attempt(&job);
    assert!(at.used_proxy && at.exit_seed);
    let f = draft.deadline_failure(&job, &runner(), &draft.notes.noted());
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Site))
    );
}

#[test]
fn a_failure_keeps_no_proxy_address() {
    let job = job(serde_json::json!({
        "id": "res", "kind": "rotating", "url": "http://u-session-tok:pw@gw.example:7000",
        "sticky_ms": 600_000, "token": {"token": "tok", "given_at_ms": 1}
    }));
    let runner = Runner {
        scraper: light_a(),
        instance: "i".into(),
    };
    let failure = Failure::new(
        FailureReason::ProxyConnect,
        "CONNECT through http://u-session-tok:pw@gw.example:7000 refused",
    );
    let record = Draft::default().into_record(&job, &runner, 1, Some(failure), Instant::now());
    assert_eq!(
        record.site_token.as_deref(),
        Some("tok"),
        "the site's token it went out with"
    );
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
            sheets: Vec::new(),
            content: nr_shared::model::ContentKind::from_static("page-a"),
            storage_key: "a/1/doc-a.html".into(),
            size: 3,
            charset: None,
            snapshots: Vec::new(),
        }),
        ..Draft::default()
    };
    let record = draft().into_record(&job, &runner(), 1, None, Instant::now());
    assert_eq!(record.artifacts.len(), 1);
    assert!(record.document.is_some());
    let failure = Failure::new(FailureReason::Storage, "store failed");
    let record = draft().into_record(&job, &runner(), 1, Some(failure), Instant::now());
    assert!(record.artifacts.is_empty() && record.document.is_none());
}

/// A draft whose engine is fetching.
fn fetching() -> Draft {
    let draft = Draft::default();
    draft.notes.enter(Phase::Fetching);
    draft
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
    let f = draft.deadline_failure(&job, &runner(), &draft.notes.noted());
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (
            FailureReason::Timeout,
            Some(&WaitedOn::Step { scraper: light_a() })
        )
    );
    draft.notes.enter(Phase::Finishing);
    let f = draft.deadline_failure(&job, &runner(), &draft.notes.noted());
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Storage))
    );
    draft.notes.enter(Phase::Downloading);
    draft.http_status = Some(200);
    let f = draft.deadline_failure(&job, &runner(), &draft.notes.noted());
    assert_eq!(f.reason, FailureReason::Timeout);
}

#[test]
fn a_page_getting_ready_at_the_deadline_is_not_the_proxys() {
    let job = job(serde_json::json!({"id": "isp-1", "kind": "isp", "url": "http://isp:3128"}));
    let draft = fetching();
    draft.notes.watched(crate::interfaces::PageTimes {
        committed: Some(Duration::from_millis(300)),
        ..Default::default()
    });
    let f = draft.deadline_failure(&job, &runner(), &draft.notes.noted());
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Site))
    );
}

/// The deadline coming while the page gets ready is said as the page's watch says a page not
/// ready: the rule that held it and the requests still open.
#[test]
fn a_page_getting_ready_at_the_deadline_names_what_held_it() {
    let job = job(serde_json::Value::Null);
    let draft = fetching();
    draft.notes.watched(crate::interfaces::PageTimes {
        committed: Some(Duration::from_millis(300)),
        ready_held_by: Some("network-busy".into()),
        open: Some("1 open, the oldest first: https://a.example/feed".into()),
        ..Default::default()
    });
    let f = draft.deadline_failure(&job, &runner(), &draft.notes.noted());
    assert!(
        f.message.contains("rule `network-busy` still held"),
        "{}",
        f.message
    );
    assert!(
        f.message.contains("https://a.example/feed"),
        "{}",
        f.message
    );
}

/// A step whose time went waiting for room in its own scraper (a page's place, a renderer's tab)
/// waited on its scraper, on either engine: no fault of the site or the exit.
#[test]
fn a_step_that_waited_for_its_scrapers_room_waited_on_its_scraper() {
    let job = job(serde_json::json!({"id": "isp-1", "kind": "isp", "url": "http://isp:3128"}));
    let draft = fetching();
    let notes = draft.notes.clone();
    let waiting = std::pin::pin!(notes.room(std::future::pending::<()>()));
    // Polled once: it waits for room, and is dropped there as a deadline drops it.
    assert!(futures::FutureExt::now_or_never(waiting).is_none());
    let f = draft.deadline_failure(&job, &runner(), &draft.notes.noted());
    assert_eq!(f.reason, FailureReason::Timeout);
    assert!(
        matches!(f.waited_on.as_deref(), Some(WaitedOn::Step { .. })),
        "{f:?}"
    );
}

/// What became of the page's requests, the hosts an earn withheld among them, reaches the step's
/// record as the engine noted it, and the record as stored (a background job's result) keeps it.
#[test]
fn the_hosts_a_page_withheld_reach_the_record() {
    let job = job(serde_json::Value::Null);
    let draft = Draft::default();
    let requests = nr_shared::model::PageRequests {
        sent: 3,
        other_site: 2,
        other_site_hosts: vec!["px.tracker.example".into(), "widgets.example".into()],
        ..Default::default()
    };
    draft.notes.requests(requests.clone());
    let record = draft.into_record(&job, &runner(), 1, None, Instant::now());
    assert_eq!(record.requests.as_ref(), Some(&requests));
    let stored: StepRecord =
        serde_json::from_str(&serde_json::to_string(&record).unwrap()).unwrap();
    assert_eq!(stored.requests, Some(requests));
}

/// A step whose exit's proxy had not yet opened the way to the site when its deadline came waited on
/// its exit (2026-12-07); once the way is open, or the document came, on the site.
#[test]
fn a_step_out_of_time_while_its_proxy_opens_the_way_waited_on_its_exit() {
    let job = job(serde_json::json!({"id": "isp-1", "kind": "isp", "url": "http://isp:3128"}));
    let draft = fetching();
    let opening = draft.notes.opening_way();
    let noted = draft.notes.noted();
    assert_eq!(stood(&noted, &runner()), WaitedOn::Exit);
    let f = draft.deadline_failure(&job, &runner(), &noted);
    assert_eq!(
        (f.reason, f.waited_on.as_deref()),
        (FailureReason::Timeout, Some(&WaitedOn::Exit))
    );
    assert!(
        f.message.contains("proxy had not yet opened the way"),
        "{}",
        f.message
    );
    drop(opening);
    assert_eq!(
        stood(&draft.notes.noted(), &runner()),
        WaitedOn::Site,
        "the way open"
    );
    let _opening = draft.notes.opening_way();
    draft.notes.document_came();
    assert_eq!(
        stood(&draft.notes.noted(), &runner()),
        WaitedOn::Site,
        "its document came"
    );
}

/// Where the step stood when it went late is its record's.
#[test]
fn where_a_step_went_late_reaches_its_record() {
    let job = job(serde_json::Value::Null);
    let draft = Draft::default();
    draft.notes.went_late(WaitedOn::Exit);
    let record = draft.into_record(&job, &runner(), 1, None, Instant::now());
    assert_eq!(record.late, Some(WaitedOn::Exit));
    let record = Draft::default().into_record(&job, &runner(), 1, None, Instant::now());
    assert_eq!(record.late, None, "never late");
}

/// 2026-12-08, logic fix: a stopped step's record carries what the judge's outcome makes of the
/// page it stood on, as last judged; learning reads it as an ended step's reason.
#[test]
fn a_stopped_step_carries_the_reason_its_page_came_to() {
    use crate::judge::judges::judgement;
    use nr_shared::model::Means;

    let job = job(serde_json::json!({"id": "isp-1", "kind": "isp", "url": "http://isp:3128"}));
    let stopped = |judged: Option<Means>, reason: FailureReason| {
        let draft = Draft::default();
        if let Some(means) = judged {
            draft.notes.judged(1, Some(&judgement(means, None, None)));
        }
        let failure = Failure::new(reason, "x");
        draft
            .into_record(&job, &runner(), 1, Some(failure), Instant::now())
            .stopped_on
    };
    assert_eq!(
        stopped(Some(Means::AddressDenied), FailureReason::Timeout),
        Some(FailureReason::ExitRefused)
    );
    assert_eq!(
        stopped(Some(Means::Blocked), FailureReason::Canceled),
        Some(FailureReason::Blocked)
    );
    // A page withheld makes no failure by itself; none was judged; or the step was not stopped.
    assert_eq!(stopped(Some(Means::Refused), FailureReason::Timeout), None);
    assert_eq!(stopped(None, FailureReason::Timeout), None);
    assert_eq!(stopped(Some(Means::Blocked), FailureReason::Connect), None);
    // A page handed over was read by the outcome itself.
    let draft = Draft {
        verdict: Some(Verdict::whole()),
        ..Draft::default()
    };
    draft
        .notes
        .judged(1, Some(&judgement(Means::Blocked, None, None)));
    let failure = Failure::new(FailureReason::Timeout, "x");
    let record = draft.into_record(&job, &runner(), 1, Some(failure), Instant::now());
    assert_eq!(record.stopped_on, None);
}
