use super::*;
use crate::model::made_up_kinds::light_a;
use crate::model::{Failure, FailureReason, SiteKeys, Timings, WaitedOn};

fn step_record(failure: Option<Failure>, http_status: Option<u16>) -> StepRecord {
    StepRecord {
        notes: Vec::new(),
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
        site_token: None,
        state: crate::model::RouteState::New,
        identity: None,
        http_status,
        verdict: None,
        failure,
        late: None,
        timings: Timings {
            total_ms: 400,
            ..Timings::default()
        },
        bytes: 0,
        traffic_bytes: 0,
        page_opened: false,
        passed_check: None,
        stopped_on: None,
        artifacts: Vec::new(),
        document: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        served_from: None,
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
    assert_eq!(
        StepMark::of(&failed(R::Connect, Some(502)), 1),
        Some(StepMark::Replied),
        "the site answered, if only with an error"
    );
    for not_marked in [
        failed(R::Connect, None),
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

/// The site denying the seed's address marks it refused on the site (owner, 2026-12-03), whatever
/// the visitor carried.
#[test]
fn an_address_denied_through_the_seed_marks_it_refused() {
    use crate::model::RouteState as S;
    for state in [S::New, S::Session, S::Warm] {
        let denied = StepRecord {
            state,
            ..failed(FailureReason::ExitRefused, Some(403))
        };
        assert_eq!(
            StepMark::of(&denied, 1),
            Some(StepMark::Refused),
            "{state:?}"
        );
    }
    assert_eq!(
        StepMark::of(&failed(FailureReason::SessionExpired, Some(403)), 1),
        Some(StepMark::Replied),
        "the session's"
    );
}

/// A visitor the site refused through the seed is its kind's: the seed is not marked refused, in
/// any state (owner, 2026-12-08, the 2026-12-07 rule withdrawn: quora's wall followed the platform
/// the browser claimed, through the same address). The site's reply is still a reply.
#[test]
fn a_refused_visitor_marks_its_seed_nothing_but_the_sites_reply() {
    use crate::model::RouteState as S;
    for reason in [FailureReason::Blocked, FailureReason::Captcha] {
        for state in [S::New, S::Session, S::Warm] {
            let refused = StepRecord {
                state,
                ..failed(reason, Some(403))
            };
            assert_eq!(
                StepMark::of(&refused, 1),
                Some(StepMark::Replied),
                "{reason:?} {state:?}"
            );
        }
    }
}

/// Every step the site answered through the seed says its group's proxy opened the way there
/// (2026-12-07); a step it did not answer says nothing of it.
#[test]
fn a_reply_from_the_site_is_every_mark_but_the_proxys_own() {
    use FailureReason as R;
    for replied in [
        StepMark::Passed { started_at_ms: 0 },
        StepMark::Slow {
            retry_after_ms: None,
        },
        StepMark::Refused,
        StepMark::Replied,
    ] {
        assert!(replied.replied(), "{replied:?}");
    }
    assert!(!StepMark::LeaveOutGroup.replied());
    assert!(!StepMark::Down.replied());
    assert!(!StepMark::HeldUp.replied());
    let marks = [
        failed(R::ExitRefused, Some(403)),
        failed(R::RateLimited, Some(429)),
        failed(R::NoSuchPage, Some(404)),
    ];
    for record in &marks {
        let mark = StepMark::of(record, 1).expect("a reply leaves a mark");
        assert!(mark.replied(), "{:?}", record.failure);
    }
}

/// A step held up at its exit marks its seed held up (2026-12-07): its time out or its tunnel
/// given up while it waited on the exit, or late standing there; one that won marks a pass.
#[test]
fn a_step_held_up_at_its_exit_marks_its_seed_held_up() {
    use FailureReason as R;
    let timed_out = step_record(
        Some(Failure::new(R::Timeout, "x").waiting_on(WaitedOn::Exit)),
        None,
    );
    assert_eq!(StepMark::of(&timed_out, 1), Some(StepMark::HeldUp));
    let gave_up = step_record(
        Some(Failure::new(R::Connect, "500").waiting_on(WaitedOn::Exit)),
        None,
    );
    assert_eq!(StepMark::of(&gave_up, 1), Some(StepMark::HeldUp));
    let mut cancelled = failed(R::Canceled, None);
    assert_eq!(StepMark::of(&cancelled, 1), None, "never late");
    cancelled.late = Some(WaitedOn::Exit);
    assert_eq!(StepMark::of(&cancelled, 1), Some(StepMark::HeldUp));
    cancelled.late = Some(WaitedOn::Site);
    assert_eq!(StepMark::of(&cancelled, 1), None, "late at the site");
    let mut won = step_record(None, Some(200));
    won.late = Some(WaitedOn::Exit);
    assert_eq!(
        StepMark::of(&won, 1_000),
        Some(StepMark::Passed { started_at_ms: 600 })
    );
}

/// A seed slowed or refused on a site, or held up on any, goes behind the others there.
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
    let held_up = SiteMarks {
        held_up: true,
        ..SiteMarks::default()
    };
    assert!(slowed.behind());
    assert!(refused.behind());
    assert!(held_up.behind());
    assert!(!SiteMarks::default().behind());
    let down_and_left_out = SiteMarks {
        down: true,
        left_out: true,
        ..SiteMarks::default()
    };
    assert!(!down_and_left_out.behind());
}

/// The one doubling rule both stores follow.
#[test]
fn a_mark_doubles_from_its_last_length_the_site_said_wins_and_the_longest_caps_both() {
    assert_eq!(doubled_ms(None, None, 1_000, 60_000), 1_000, "the first");
    assert_eq!(doubled_ms(None, Some(1_000), 1_000, 60_000), 2_000);
    assert_eq!(doubled_ms(None, Some(40_000), 1_000, 60_000), 60_000);
    assert_eq!(doubled_ms(Some(90_000), Some(1_000), 1_000, 60_000), 60_000);
    assert_eq!(
        doubled_ms(Some(0), None, 1_000, 60_000),
        1,
        "never less than 1 ms"
    );
}

/// A pass forgets a mark unless it is still on and was set after the step started.
#[test]
fn a_pass_forgets_a_mark_unless_it_is_on_and_set_after_the_step_started() {
    // Set at 10_000 for 1_000.
    assert!(outlives_pass(Some(11_000), Some(1_000), 9_999));
    assert!(!outlives_pass(Some(11_000), Some(1_000), 10_000));
    assert!(!outlives_pass(None, Some(1_000), 9_999), "the mark ended");
    assert!(
        !outlives_pass(Some(11_000), None, 9_999),
        "its length forgotten"
    );
}
