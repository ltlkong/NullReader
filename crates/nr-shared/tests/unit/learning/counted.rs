use super::*;
use crate::model::made_up_kinds::light_a;
use crate::model::{
    Answer, EngineClass, Failure, FailureReason, GroupKey, Means, Timings, Verdict,
};

const LIGHT: Option<EngineClass> = Some(EngineClass::Light);
const HEAVY: Option<EngineClass> = Some(EngineClass::Heavy);

fn record() -> StepRecord {
    StepRecord {
        task_id: uuid::Uuid::nil(),
        step_id: 0,
        scraper: light_a(),
        instance: String::new(),
        claimed_at_ms: 0,
        url: "https://a.example/p".into(),
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: Some("tpl_1".into()),
        },
        proxy_id: Some("isp".into()),
        sticky_session: false,
        state: crate::model::RouteState::New,
        identity: None,
        http_status: Some(200),
        verdict: Some(Verdict::whole()),
        failure: None,
        timings: Timings {
            ttfb_ms: Some(300),
            commit_ms: Some(350),
            ready_ms: Some(1_200),
            fetch_ms: Some(900),
            total_ms: 1_500,
            ..Timings::default()
        },
        bytes: 0,
        traffic_bytes: 0,
        page_opened: true,
        artifacts: Vec::new(),
        document: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
    }
}

fn failed(reason: FailureReason) -> StepRecord {
    StepRecord {
        failure: Some(Failure::new(reason, "x")),
        verdict: None,
        page_opened: false,
        ..record()
    }
}

fn challenged(o: StepRecord) -> StepRecord {
    StepRecord {
        verdict: Some(Verdict {
            means: Some(Means::Challenged),
            ..Verdict::whole()
        }),
        ..o
    }
}

fn counts(pairs: &[(Counter, f64)]) -> Counts {
    let mut c = Counts::default();
    for (counter, by) in pairs {
        c.add(*counter, *by);
    }
    c
}

fn kind(state: State) -> Row {
    Row::Kind {
        scraper: light_a(),
        state,
    }
}

fn exit(kept: bool) -> Row {
    Row::Exit {
        scraper: light_a(),
        kept,
        seed: "isp".into(),
    }
}

/// The operator's group `dc`, of the seed `isp`.
fn dc() -> GroupKey {
    GroupKey::of("isp", Some("dc"))
}

fn group() -> Row {
    Row::Group {
        scraper: light_a(),
        group: dc(),
    }
}

fn door() -> Row {
    Row::Door { seed: "isp".into() }
}

fn group_door() -> Row {
    Row::GroupDoor { group: dc() }
}

#[test]
fn a_whole_page_counts_its_ready_time_its_document_and_its_door() {
    use Counter::*;

    let c = counted(&record(), LIGHT, Some("DE"), Some(&dc())).unwrap();
    assert_eq!(c.country.as_deref(), Some("de"));
    let passed = counts(&[(Passed, 1.0)]);
    assert_eq!(
        c.rows,
        [
            (
                kind(State::New),
                counts(&[
                    (Passed, 1.0),
                    (Collected, 1.0),
                    (Whole, 1.0),
                    (WholeMs, 1_200.0)
                ])
            ),
            (
                exit(false),
                counts(&[(Passed, 1.0), (Documents, 1.0), (DocumentMs, 350.0)])
            ),
            (group(), passed),
            (door(), passed),
            (group_door(), passed),
        ]
    );
}

#[test]
fn a_document_fetched_alone_counts_its_fetch() {
    let mut o = record();
    o.timings.ready_ms = None;
    o.timings.commit_ms = None;
    let c = counted(&o, LIGHT, None, None).unwrap();
    assert_eq!(c.rows[0].1.whole_ms, 900.0);
    assert_eq!(c.rows[1].1.document_ms, 300.0, "the time to its headers");
    let rows: Vec<&Row> = c.rows.iter().map(|(row, _)| row).collect();
    assert_eq!(
        rows,
        [&kind(State::New), &exit(false), &door()],
        "a seed of no group has no group row, nor a group's door"
    );
}

/// A light step whose page was still incomplete at its readiness bound.
#[test]
fn a_page_not_whole_counts_passed_and_collected_never_whole() {
    use Counter::*;

    let not_whole = StepRecord {
        verdict: Some(Verdict {
            means: Some(Means::Incomplete),
            rule: Some("page-loading".into()),
            ..Verdict::whole()
        }),
        page_opened: true,
        ..failed(FailureReason::NotWhole)
    };
    let passed = counts(&[(Passed, 1.0)]);
    for opened in [true, false] {
        let o = StepRecord {
            page_opened: opened,
            ..not_whole.clone()
        };
        let c = counted(&o, LIGHT, None, Some(&dc())).unwrap();
        assert_eq!(
            c.rows,
            [
                (kind(State::New), counts(&[(Passed, 1.0), (Collected, 1.0)])),
                (
                    exit(false),
                    counts(&[(Passed, 1.0), (Documents, 1.0), (DocumentMs, 350.0)])
                ),
                (group(), passed),
                (door(), passed),
                (group_door(), passed),
            ],
            "page opened: {opened}"
        );
    }
}

/// Light's renderer failing to render, or a session identity its client cannot present, is a
/// service fault (render not made) that counts nothing, not even the exit's time.
#[test]
fn a_render_the_engine_could_not_make_adds_nothing() {
    for verdict in [
        Some(Verdict {
            means: Some(Means::Incomplete),
            rule: Some("page-loading".into()),
            ..Verdict::whole()
        }),
        Some(Verdict::whole()),
        None,
    ] {
        let o = StepRecord {
            verdict: verdict.clone(),
            page_opened: verdict.is_some(),
            ..failed(FailureReason::RenderFailed)
        };
        assert!(!crate::tasks::ends::not_whole(&o));
        assert_eq!(counted(&o, LIGHT, None, Some(&dc())), None, "{verdict:?}");
    }
}

/// A reply its scraper does not take as a page adds nothing at all.
#[test]
fn a_reply_that_is_no_page_to_its_scraper_adds_nothing() {
    let o = StepRecord {
        verdict: Some(Verdict::whole()),
        http_status: Some(200),
        ..failed(FailureReason::NotAPage)
    };
    assert_eq!(counted(&o, HEAVY, None, Some(&dc())), None);
}

/// Stopped after its reply was judged incomplete, the site had let it in.
#[test]
fn a_step_stopped_after_its_page_was_judged_incomplete_counts_passed_and_stopped() {
    use Counter::*;

    let o = StepRecord {
        verdict: Some(Verdict {
            means: Some(Means::Incomplete),
            rule: Some("page-loading".into()),
            ..Verdict::whole()
        }),
        page_opened: true,
        ..failed(FailureReason::Timeout)
    };
    let c = counted(&o, LIGHT, None, Some(&dc())).unwrap();
    let passed = counts(&[(Passed, 1.0)]);
    assert_eq!(
        c.rows,
        [
            (
                kind(State::New),
                counts(&[(Passed, 1.0), (Stopped, 1.0), (StoppedMs, 1_500.0)])
            ),
            (
                exit(false),
                counts(&[(Passed, 1.0), (Documents, 1.0), (DocumentMs, 350.0)])
            ),
            (group(), passed),
            (door(), passed),
            (group_door(), passed),
        ]
    );
}

#[test]
fn a_refusal_at_the_door_is_the_seeds_and_not_its_rows_of_the_kind() {
    let refused = counts(&[(Counter::Refused, 1.0)]);
    for class in [LIGHT, HEAVY] {
        let c = counted(&failed(FailureReason::Blocked), class, None, Some(&dc())).unwrap();
        assert_eq!(
            c.rows,
            [
                (kind(State::New), refused),
                (door(), refused),
                (group_door(), refused),
            ],
            "{class:?}"
        );
    }
}

#[test]
fn a_page_that_opened_lets_the_seed_in_whatever_met_it_inside() {
    // Its own requests refused, by a rule of them: the page had opened.
    let o = StepRecord {
        page_opened: true,
        ..challenged(failed(FailureReason::Blocked))
    };
    let c = counted(&o, LIGHT, None, Some(&dc())).unwrap();
    let refused = counts(&[(Counter::Refused, 1.0)]);
    let passed = counts(&[(Counter::Passed, 1.0)]);
    assert_eq!(
        c.rows,
        [
            (kind(State::New), refused),
            (exit(false), refused),
            (group(), refused),
            (door(), passed),
            (group_door(), passed),
        ]
    );
}

#[test]
fn a_page_that_opened_then_went_on_to_a_document_the_site_refused_is_refused_at_the_door() {
    // A shell opened the page; its script went to the results address.
    let o = StepRecord {
        http_status: Some(429),
        verdict: Some(Verdict {
            means: Some(Means::Blocked),
            ..Verdict::whole()
        }),
        page_opened: false,
        ..failed(FailureReason::Blocked)
    };
    let refused = counts(&[(Counter::Refused, 1.0)]);
    for class in [LIGHT, HEAVY] {
        let c = counted(&o, class, None, Some(&dc())).unwrap();
        assert_eq!(
            c.rows,
            [
                (kind(State::New), refused),
                (door(), refused),
                (group_door(), refused),
            ],
            "{class:?}"
        );
    }
}

/// The site denied the exit's address: refused at the seed's door alone, nothing of the kind.
#[test]
fn an_address_denied_is_refused_at_the_door_alone() {
    let o = StepRecord {
        http_status: Some(403),
        verdict: Some(Verdict {
            means: Some(Means::AddressDenied),
            ..Verdict::whole()
        }),
        ..failed(FailureReason::ExitRefused)
    };
    let refused = counts(&[(Counter::Refused, 1.0)]);
    for class in [LIGHT, HEAVY] {
        let c = counted(&o, class, None, Some(&dc())).unwrap();
        assert_eq!(
            c.rows,
            [(door(), refused), (group_door(), refused)],
            "{class:?}"
        );
    }
}

#[test]
fn a_check_that_stops_light_at_its_document_says_nothing_of_the_door() {
    let o = challenged(failed(FailureReason::Captcha));
    let c = counted(&o, LIGHT, None, Some(&dc())).unwrap();
    let refused = counts(&[(Counter::Refused, 1.0)]);
    assert_eq!(
        c.rows,
        [
            (kind(State::New), refused),
            (exit(false), refused),
            (group(), refused),
        ],
        "the check asks who the visitor is: light, not its seed"
    );
    let c = counted(&o, HEAVY, None, Some(&dc())).unwrap();
    let rows: Vec<&Row> = c.rows.iter().map(|(row, _)| row).collect();
    assert_eq!(
        rows,
        [&kind(State::New), &door(), &group_door()],
        "a browser the check stopped was turned away at the door"
    );
}

#[test]
fn a_step_the_plan_no_longer_holds_counts_no_door() {
    let c = counted(&record(), None, None, Some(&dc())).unwrap();
    assert!(!c.rows.iter().any(|(row, _)| row.of_door()));
}

#[test]
fn what_says_nothing_of_the_route_adds_nothing() {
    let expired = failed(FailureReason::SessionExpired);
    let rate_limited = failed(FailureReason::RateLimited);
    let mut proxy = failed(FailureReason::ProxyConnect);
    proxy.timings.ttfb_ms = None;
    proxy.timings.commit_ms = None;
    for o in [expired, rate_limited, proxy] {
        assert_eq!(counted(&o, LIGHT, None, None), None, "{:?}", o.failure);
    }
    let not_found = StepRecord {
        http_status: Some(404),
        verdict: Some(Verdict {
            means: Some(Means::NotFound),
            ..Verdict::whole()
        }),
        answer: Some(Answer::NotFound),
        ..record()
    };
    assert!(not_found.sites_answer());
    assert_eq!(counted(&not_found, LIGHT, None, None), None);
}

#[test]
fn a_stopped_step_counts_how_long_it_ran_and_what_its_page_was() {
    use Counter::*;

    let mut o = failed(FailureReason::Canceled);
    o.verdict = Some(Verdict::whole());
    o.page_opened = true;
    let c = counted(&o, LIGHT, None, None).unwrap();
    assert_eq!(
        c.rows[0].1,
        counts(&[(Passed, 1.0), (Stopped, 1.0), (StoppedMs, 1_500.0)])
    );
    let mut o = failed(FailureReason::Timeout);
    o.verdict = Some(Verdict {
        means: Some(Means::Challenged),
        ..Verdict::whole()
    });
    let c = counted(&o, LIGHT, None, None).unwrap();
    assert_eq!(
        c.rows[0].1,
        counts(&[(Refused, 1.0), (Stopped, 1.0), (StoppedMs, 1_500.0)])
    );
    assert_eq!(
        c.rows[1].1,
        counts(&[(Refused, 1.0)]),
        "turned away: no document"
    );
}

/// A step that ran out of time, or was cancelled, before its document came adds nothing.
#[test]
fn a_step_stopped_before_its_page_was_judged_adds_nothing() {
    for reason in [FailureReason::Timeout, FailureReason::Canceled] {
        let mut o = failed(reason);
        o.timings = Timings {
            total_ms: 30_000,
            ..Timings::default()
        };
        assert_eq!(counted(&o, LIGHT, None, Some(&dc())), None, "{reason:?}");
    }
}

#[test]
fn a_session_and_a_warm_page_count_on_their_states_through_a_kept_exit() {
    let session = StepRecord {
        state: crate::model::RouteState::Session,
        ..record()
    };
    let c = counted(&session, HEAVY, None, Some(&dc())).unwrap();
    assert_eq!(c.rows[0].0, kind(State::Session));
    assert_eq!(c.rows[1].0, exit(true));
    assert_eq!(
        c.rows.len(),
        2,
        "a group and a door count new visitors only"
    );
    let warm = StepRecord {
        state: crate::model::RouteState::Warm,
        ..record()
    };
    let c = counted(&warm, HEAVY, None, None).unwrap();
    assert_eq!(c.rows[0].0, kind(State::Warm));
    assert_eq!(
        c.rows[1],
        (exit(true), counts(&[(Counter::Passed, 1.0)])),
        "a warm page fetched no document through its exit"
    );
}

#[test]
fn the_vendor_named_on_the_page_is_carried() {
    let o = StepRecord {
        verdict: Some(Verdict {
            vendor: Some("vendor-a".into()),
            ..Verdict::whole()
        }),
        ..record()
    };
    assert_eq!(
        counted(&o, LIGHT, None, None).unwrap().vendor.as_deref(),
        Some("vendor-a")
    );
}
