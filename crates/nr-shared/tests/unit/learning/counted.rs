use super::*;
use crate::model::made_up_kinds::light_a;
use crate::model::{Answer, Failure, FailureReason, GroupKey, Means, Timings, Verdict};

/// A step the plan that set it still holds.
const PLANNED: bool = true;

fn record() -> StepRecord {
    StepRecord {
        notes: Vec::new(),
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
        site_token: None,
        state: crate::model::RouteState::New,
        identity: None,
        http_status: Some(200),
        verdict: Some(Verdict::whole()),
        failure: None,
        late: None,
        timings: Timings {
            ttfb_ms: Some(300),
            commit_ms: Some(320),
            document_ms: Some(350),
            ready_ms: Some(1_200),
            fetch_ms: Some(900),
            total_ms: 1_500,
            ..Timings::default()
        },
        bytes: 0,
        traffic_bytes: 0,
        page_opened: true,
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

    let c = counted(
        &record(),
        PLANNED,
        Some(Country::from_static("DE")),
        Some(&dc()),
    )
    .unwrap();
    assert_eq!(c.country, Some(Country::from_static("DE")));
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
                    (WholeMs, 1_200.0),
                    (Documents, 1.0),
                    (DocumentMs, 350.0)
                ])
            ),
            (exit(false), passed),
            (group(), passed),
            (door(), passed),
            (group_door(), passed),
        ]
    );
}

/// 2026-12-08: a step's time to its document is to its document whole and parsed, never to
/// its reply's head or its page's commit: one whose document never was counts none.
#[test]
fn a_document_never_parsed_counts_no_time_to_it() {
    let mut o = record();
    o.timings.document_ms = None;
    let c = counted(&o, PLANNED, None, None).unwrap();
    assert_eq!((c.rows[0].1.documents, c.rows[0].1.document_ms), (0.0, 0.0));
}

#[test]
fn a_document_fetched_alone_counts_its_fetch() {
    let mut o = record();
    o.timings.ready_ms = None;
    o.timings.commit_ms = None;
    o.timings.document_ms = Some(900);
    let c = counted(&o, PLANNED, None, None).unwrap();
    assert_eq!(c.rows[0].1.whole_ms, 900.0);
    assert_eq!(
        c.rows[0].1.document_ms, 900.0,
        "the time to its body's end, where a reply taken as sent is whole and parsed"
    );
    assert_eq!(c.rows[1].1.documents, 0.0, "the kind's time, never its exit's");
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
        let c = counted(&o, PLANNED, None, Some(&dc())).unwrap();
        assert_eq!(
            c.rows,
            [
                (
                    kind(State::New),
                    counts(&[
                        (Passed, 1.0),
                        (Collected, 1.0),
                        (Documents, 1.0),
                        (DocumentMs, 350.0)
                    ])
                ),
                (exit(false), passed),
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
        assert_eq!(counted(&o, PLANNED, None, Some(&dc())), None, "{verdict:?}");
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
    assert_eq!(counted(&o, PLANNED, None, Some(&dc())), None);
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
    let c = counted(&o, PLANNED, None, Some(&dc())).unwrap();
    let passed = counts(&[(Passed, 1.0)]);
    assert_eq!(
        c.rows,
        [
            (
                kind(State::New),
                counts(&[
                    (Passed, 1.0),
                    (Stopped, 1.0),
                    (StoppedMs, 1_500.0),
                    (Documents, 1.0),
                    (DocumentMs, 350.0)
                ])
            ),
            (exit(false), passed),
            (group(), passed),
            (door(), passed),
            (group_door(), passed),
        ]
    );
}

/// 2026-12-08, logic fix: whom a refusal turned away is the ends table's alone. The visitor turned
/// away before its page opened is its kind's, with what it cost (owner, 2026-12-08), and its exit's
/// and its group's: it says nothing of the door, a light kind's or a browser's. So a light kind refused by
/// what it is counts on its kind, and a browser held on a check is its kind's to pay.
#[test]
fn a_visitor_refused_before_its_page_opened_is_its_kinds_and_nothing_of_the_door() {
    use Counter::*;

    let refused = counts(&[(Refused, 1.0)]);
    let kind_refused = counts(&[(Refused, 1.0), (RefusedMs, 1_500.0)]);
    let c = counted(&failed(FailureReason::Blocked), PLANNED, None, Some(&dc())).unwrap();
    assert_eq!(
        c.rows,
        [
            (kind(State::New), kind_refused),
            (exit(false), refused),
            (group(), refused),
        ]
    );
    // Stopped on a check before its page opened: how long it ran is its kind's.
    let mut stopped = challenged(failed(FailureReason::Timeout));
    stopped.stopped_on = Some(FailureReason::Blocked);
    stopped.timings.total_ms = 30_000;
    let c = counted(&stopped, PLANNED, None, Some(&dc())).unwrap();
    assert_eq!(
        c.rows,
        [
            (
                kind(State::New),
                counts(&[
                    (Refused, 1.0),
                    (RefusedMs, 30_000.0),
                    (Stopped, 1.0),
                    (StoppedMs, 30_000.0)
                ])
            ),
            (exit(false), refused),
            (group(), refused),
        ]
    );
    // Past the door the same, and its door let it in.
    let past = StepRecord {
        page_opened: true,
        ..failed(FailureReason::Blocked)
    };
    let c = counted(&past, PLANNED, None, Some(&dc())).unwrap();
    assert_eq!(c.rows[0], (kind(State::New), kind_refused));
    assert_eq!(c.rows[3], (door(), counts(&[(Passed, 1.0)])));
}

#[test]
fn a_page_that_opened_lets_the_seed_in_whatever_met_it_inside() {
    // Its own requests refused, by a rule of them: the page had opened.
    let o = StepRecord {
        page_opened: true,
        ..challenged(failed(FailureReason::Blocked))
    };
    let c = counted(&o, PLANNED, None, Some(&dc())).unwrap();
    let refused = counts(&[(Counter::Refused, 1.0)]);
    let kind_refused = counts(&[(Counter::Refused, 1.0), (Counter::RefusedMs, 1_500.0)]);
    let passed = counts(&[(Counter::Passed, 1.0)]);
    assert_eq!(
        c.rows,
        [
            (kind(State::New), kind_refused),
            (exit(false), refused),
            (group(), refused),
            (door(), passed),
            (group_door(), passed),
        ]
    );
}

#[test]
fn a_page_that_opened_then_went_on_to_a_document_the_site_refused_is_the_visitors_refusal() {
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
    let c = counted(&o, PLANNED, None, Some(&dc())).unwrap();
    let rows: Vec<&Row> = c.rows.iter().map(|(row, _)| row).collect();
    assert_eq!(rows, [&kind(State::New), &exit(false), &group()]);
}

/// The site denied the exit's address: refused at the seed's door alone, with what it took
/// (2026-12-08, logic fix: what a failure at the door costs), nothing of the kind.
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
    let refused = counts(&[(Counter::Refused, 1.0), (Counter::RefusedMs, 1_500.0)]);
    let c = counted(&o, PLANNED, None, Some(&dc())).unwrap();
    assert_eq!(c.rows, [(door(), refused), (group_door(), refused)]);
    // Out directly there is no door: nothing at all.
    let direct = StepRecord {
        proxy_id: None,
        ..o
    };
    assert_eq!(counted(&direct, PLANNED, None, None), None);
}

/// 2026-12-08, logic fix: a check that stops a visitor at its document asks who the visitor is,
/// a light kind or a browser: its kind's, nothing of the door.
#[test]
fn a_check_that_stops_a_visitor_at_its_document_says_nothing_of_the_door() {
    let o = challenged(failed(FailureReason::Captcha));
    let refused = counts(&[(Counter::Refused, 1.0)]);
    let kind_refused = counts(&[(Counter::Refused, 1.0), (Counter::RefusedMs, 1_500.0)]);
    let c = counted(&o, PLANNED, None, Some(&dc())).unwrap();
    assert_eq!(
        c.rows,
        [
            (kind(State::New), kind_refused),
            (exit(false), refused),
            (group(), refused),
        ]
    );
}

#[test]
fn a_step_the_plan_no_longer_holds_counts_no_door() {
    let c = counted(&record(), false, None, Some(&dc())).unwrap();
    assert!(!c.rows.iter().any(|(row, _)| row.of_door()));
}

#[test]
fn what_says_nothing_of_the_route_adds_nothing() {
    let expired = failed(FailureReason::SessionExpired);
    let rate_limited = failed(FailureReason::RateLimited);
    let mut proxy = failed(FailureReason::ProxyConnect);
    proxy.timings.ttfb_ms = None;
    proxy.timings.commit_ms = None;
    proxy.timings.document_ms = None;
    for o in [expired, rate_limited, proxy] {
        assert_eq!(counted(&o, PLANNED, None, None), None, "{:?}", o.failure);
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
    assert_eq!(counted(&not_found, PLANNED, None, None), None);
}

#[test]
fn a_stopped_step_counts_how_long_it_ran_and_what_its_page_was() {
    use Counter::*;

    let mut o = failed(FailureReason::Canceled);
    o.verdict = Some(Verdict::whole());
    o.page_opened = true;
    // Its page whole and ready, it ran its route until then: what was done on the page after
    // (actions, the walk) is not counted.
    let c = counted(&o, PLANNED, None, None).unwrap();
    assert_eq!(
        c.rows[0].1,
        counts(&[
            (Passed, 1.0),
            (Stopped, 1.0),
            (StoppedMs, 1_200.0),
            (Documents, 1.0),
            (DocumentMs, 350.0)
        ])
    );
    // A page with no time to become ready (a reply not run as a page): how long it ran.
    o.timings.ready_ms = None;
    let c = counted(&o, PLANNED, None, None).unwrap();
    assert_eq!(
        c.rows[0].1,
        counts(&[
            (Passed, 1.0),
            (Stopped, 1.0),
            (StoppedMs, 1_500.0),
            (Documents, 1.0),
            (DocumentMs, 350.0)
        ])
    );
    let mut o = failed(FailureReason::Timeout);
    o.verdict = Some(Verdict {
        means: Some(Means::Challenged),
        ..Verdict::whole()
    });
    o.stopped_on = Some(FailureReason::Blocked);
    // A check ready on the page is still on its route: how long it ran counts.
    let c = counted(&o, PLANNED, None, None).unwrap();
    assert_eq!(
        c.rows[0].1,
        counts(&[
            (Refused, 1.0),
            (RefusedMs, 1_500.0),
            (Stopped, 1.0),
            (StoppedMs, 1_500.0)
        ])
    );
    assert_eq!(
        c.rows[1].1,
        counts(&[(Refused, 1.0)]),
        "turned away: no document"
    );
}

/// 2026-12-08, logic fix: a stopped step's page is read by the reason the judge's outcome gave it
/// (`StepRecord::stopped_on`), through that reason's row, as a step that ended on it is: one
/// reading of a page's refusal, never a mapping of learning's own.
#[test]
fn a_stopped_steps_page_says_what_its_reason_says() {
    let stopped = |verdict: Means, on: Option<FailureReason>, page_opened: bool| StepRecord {
        verdict: Some(Verdict {
            means: Some(verdict),
            ..Verdict::whole()
        }),
        stopped_on: on,
        page_opened,
        ..failed(FailureReason::Timeout)
    };
    let saying = |o: &StepRecord| {
        let said = said(o, PLANNED);
        (said.visitor, said.door)
    };
    // An address denied through a seed: the door's alone, as `exit_refused` is.
    let denied = stopped(Means::AddressDenied, Some(FailureReason::ExitRefused), false);
    assert_eq!(saying(&denied), (None, Some(Saying::Refused)));
    assert_eq!(saying(&failed(FailureReason::ExitRefused)), saying(&denied));
    // Out directly the outcome makes it `blocked`: the visitor refused, as a step ended on it.
    let direct = StepRecord {
        proxy_id: None,
        ..stopped(Means::AddressDenied, Some(FailureReason::Blocked), false)
    };
    assert_eq!(saying(&direct), (Some(Saying::Refused), None));
    // A check a proven session met: the session expired, which says nothing of the route.
    let expired = StepRecord {
        state: State::Session,
        ..stopped(Means::Challenged, Some(FailureReason::SessionExpired), false)
    };
    assert_eq!(saying(&expired), (None, None));
    let c = counted(&expired, PLANNED, None, Some(&dc())).unwrap();
    assert_eq!(
        c.rows,
        [(
            kind(State::Session),
            counts(&[(Counter::Stopped, 1.0), (Counter::StoppedMs, 1_500.0)])
        )],
        "its stop, no refusal and no time to a document turned away"
    );
    // A page withheld makes no failure by itself: its page's opening alone says.
    let withheld = stopped(Means::Refused, None, false);
    assert_eq!(saying(&withheld), (None, None));
    let opened = stopped(Means::Refused, None, true);
    assert_eq!(saying(&opened), (Some(Saying::In), Some(Saying::In)));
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
        assert_eq!(counted(&o, PLANNED, None, Some(&dc())), None, "{reason:?}");
    }
}

#[test]
fn a_session_and_a_warm_page_count_on_their_states_through_a_kept_exit() {
    let session = StepRecord {
        state: crate::model::RouteState::Session,
        ..record()
    };
    let c = counted(&session, PLANNED, None, Some(&dc())).unwrap();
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
    let c = counted(&warm, PLANNED, None, None).unwrap();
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
        counted(&o, PLANNED, None, None).unwrap().vendor.as_deref(),
        Some("vendor-a")
    );
}
