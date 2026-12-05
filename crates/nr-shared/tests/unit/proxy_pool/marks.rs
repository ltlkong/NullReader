use super::*;
use crate::model::made_up_kinds::light_a;
use crate::model::{Failure, FailureReason, SiteKeys, Timings};

fn step_record(failure: Option<Failure>, http_status: Option<u16>) -> StepRecord {
    StepRecord {
        task_id: uuid::Uuid::nil(),
        step_id: 0,
        scraper: light_a(),
        instance: String::new(),
        claimed_at_ms: 0,
        url: "https://a.example/".into(),
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: None,
        },
        proxy_id: Some("isp".into()),
        sticky_session: false,
        state: crate::model::RouteState::New,
        identity: None,
        http_status,
        verdict: None,
        failure,
        timings: Timings {
            total_ms: 400,
            ..Timings::default()
        },
        bytes: 0,
        traffic_bytes: 0,
        page_opened: false,
        artifacts: Vec::new(),
        document: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
    }
}

fn failed(reason: FailureReason, status: Option<u16>) -> StepRecord {
    step_record(Some(Failure::new(reason, "x")), status)
}

#[test]
fn outcomes_map_to_marks() {
    use FailureReason as R;
    assert_eq!(
        StepMark::of(&step_record(None, Some(200)), 1_000),
        Some(StepMark::Passed { started_at_ms: 600 })
    );
    assert_eq!(
        StepMark::of(&failed(R::RateLimited, Some(429)), 1),
        Some(StepMark::Slow {
            retry_after_ms: None
        })
    );
    assert_eq!(
        StepMark::of(&failed(R::ProxyConnect, None), 1),
        Some(StepMark::LeaveOutGroup)
    );
    assert_eq!(
        StepMark::of(&failed(R::ProxyUnavailable, None), 1),
        Some(StepMark::Down)
    );
    for not_marked in [
        failed(R::Connect, None),
        failed(R::Connect, Some(502)),
        failed(R::ExitDns, None),
        failed(R::Unavailable, None),
        failed(R::Internal, None),
        failed(R::Timeout, None),
        failed(R::Canceled, None),
    ] {
        assert_eq!(
            StepMark::of(&not_marked, 1),
            None,
            "{:?}",
            not_marked.failure
        );
    }
}

#[test]
fn retry_after_is_the_sites_word_when_it_said_one() {
    let mut limited = failed(FailureReason::RateLimited, Some(429));
    limited.failure.as_mut().unwrap().retry_after_ms = Some(5_000);
    assert_eq!(
        StepMark::of(&limited, 1),
        Some(StepMark::Slow {
            retry_after_ms: Some(5_000)
        })
    );
    limited.failure.as_mut().unwrap().retry_after_ms = Some(0);
    assert_eq!(
        StepMark::of(&limited, 1),
        Some(StepMark::Slow {
            retry_after_ms: None
        }),
        "no time is no word"
    );
    let json = serde_json::to_string(limited.failure.as_ref().unwrap()).unwrap();
    let back: Failure = serde_json::from_str(&json).unwrap();
    assert_eq!(back.retry_after_ms, Some(0));
    let written: Failure =
        serde_json::from_str(r#"{"reason":"rate_limited","message":"x"}"#).unwrap();
    assert_eq!(written.retry_after_ms, None, "absent by default");
}

/// A refusal the judge holds against the exit marks the seed refused on the site.
#[test]
fn a_refusal_of_the_exits_address_marks_the_seed_refused() {
    use FailureReason as R;
    assert_eq!(
        StepMark::of(&failed(R::ExitRefused, Some(403)), 1),
        Some(StepMark::Refused)
    );
    for not_marked in [
        failed(R::Blocked, Some(403)),
        failed(R::Captcha, Some(200)),
        failed(R::SessionExpired, Some(403)),
    ] {
        assert_eq!(
            StepMark::of(&not_marked, 1),
            None,
            "{:?}",
            not_marked.failure
        );
    }
}

/// A seed slowed or refused on a site goes behind the others there.
#[test]
fn slowed_or_refused_goes_behind() {
    let slowed = SiteMarks {
        slowed: true,
        ..SiteMarks::default()
    };
    let refused = SiteMarks {
        refused: true,
        ..SiteMarks::default()
    };
    assert!(slowed.behind());
    assert!(refused.behind());
    assert!(!SiteMarks::default().behind());
    let down_and_left_out = SiteMarks {
        down: true,
        left_out: true,
        ..SiteMarks::default()
    };
    assert!(!down_and_left_out.behind());
}
