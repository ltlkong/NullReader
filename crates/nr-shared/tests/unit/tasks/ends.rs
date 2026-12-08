use crate::model::made_up_kinds::light_a;
use crate::model::{
    Blame, Failure, FailureReason as R, GroupKey, Refusal, SiteKeys, StepRecord, TaskEnd, Timings,
    WaitedOn,
};

use super::*;
use crate::proxy_pool::{ExitAddress, TokenDrop};

/// A light step that failed with `failure`, its page not judged.
fn failed(failure: Failure) -> StepRecord {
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
            template: None,
        },
        proxy_id: None,
        site_token: None,
        state: crate::model::RouteState::New,
        identity: None,
        http_status: Some(200),
        verdict: None,
        failure: Some(failure),
        timings: Timings::default(),
        bytes: 0,
        traffic_bytes: 0,
        page_opened: false,
        passed_check: None,
        stopped_on: None,
        answer: None,
        artifacts: Vec::new(),
        document: None,
        session_captured: None,
        capture_failure: None,
        requests: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        late: None,
        served_from: None,
    }
}

/// What a row says, in short, to compare rows by.
#[derive(Debug, PartialEq)]
struct Said {
    blame: Blame,
    changes_exit: bool,
    at_its_address: bool,
    leaves_out: LeavesOut,
    refused: Option<Refusal>,
    marks: Option<Mark>,
    kills_session: bool,
    learns: Learns,
    ends: &'static str,
}

fn said(reason: FailureReason) -> Said {
    let row = row(reason);
    Said {
        blame: row.blame,
        changes_exit: row.changes_exit,
        at_its_address: row.at_its_address,
        leaves_out: row.leaves_out,
        refused: row.refused,
        marks: row.marks,
        kills_session: row.kills_session,
        learns: row.learns,
        ends: match row.ends {
            Ends::Never => "never",
            Ends::Task(_) => "task",
            Ends::After(_) => "after",
            Ends::OwnAnswer => "own answer",
        },
    }
}

/// Nothing follows: the base every row departs from.
fn plain(blame: Blame) -> Said {
    Said {
        blame,
        changes_exit: false,
        at_its_address: false,
        leaves_out: LeavesOut::Nothing,
        refused: None,
        marks: None,
        kills_session: false,
        learns: Learns::Document,
        ends: "never",
    }
}

/// The next route goes through another exit: no answer through it, or a fault on the way.
fn no_answer(blame: Blame) -> Said {
    Said {
        changes_exit: true,
        ..plain(blame)
    }
}

/// A refused visitor is its kind's: it marks nothing on its exit (owner, 2026-12-08).
#[test]
fn the_site_turning_the_visitor_away_refuses_the_visitor_and_marks_nothing_on_its_exit() {
    let refused = Said {
        at_its_address: true,
        refused: Some(Refusal::Visitor),
        kills_session: true,
        learns: Learns::TurnedAway,
        ..plain(Blame::Site)
    };
    assert_eq!(said(R::Blocked), refused);
    assert_eq!(said(R::Captcha), refused);
}

#[test]
fn the_exits_address_denied_refuses_the_address_and_changes_the_exit() {
    assert_eq!(
        said(R::ExitRefused),
        Said {
            changes_exit: true,
            at_its_address: true,
            refused: Some(Refusal::Address),
            marks: Some(Mark::Refused),
            kills_session: true,
            learns: Learns::TurnedAway,
            ..plain(Blame::Exit)
        }
    );
}

/// A refused visitor marks nothing on its exit, the 2026-12-07 rule withdrawn (owner, 2026-12-08: a
/// wall measured to follow the platform a browser claimed, not its address); only the address
/// denied marks the exit refused. A refused visitor that went late standing at its exit marks it
/// held up, as any end of no mark of its own does.
#[test]
fn only_the_address_denied_marks_the_exit_refused() {
    let mark =
        |reason, late: Option<WaitedOn>| exit_mark(&Failure::new(reason, "x"), late.as_ref());
    for reason in [R::Blocked, R::Captcha] {
        assert_eq!(mark(reason, None), None, "{reason:?}");
        assert_eq!(
            mark(reason, Some(WaitedOn::Exit)),
            Some(Mark::HeldUp),
            "{reason:?}"
        );
    }
    assert_eq!(mark(R::ExitRefused, None), Some(Mark::Refused));
    assert_eq!(mark(R::RateLimited, None), Some(Mark::Slowed));
}

/// 2026-12-07: a seed whose proxy held its steps up on `CONNECT` is marked held up: a step
/// whose time ran out, or whose tunnel its proxy gave up with its own server error, while it waited
/// on its exit, and any step that went late standing there whose row marks nothing else. A step
/// cancelled at its exit before it went late, or held up at the site, marks nothing.
#[test]
fn a_step_held_up_at_its_exit_marks_it_held_up() {
    let at = |reason, on: Option<WaitedOn>| {
        let failure = Failure::new(reason, "x");
        match on {
            Some(on) => failure.waiting_on(on),
            None => failure,
        }
    };
    let exit = Some(WaitedOn::Exit);
    let site = Some(WaitedOn::Site);
    let mark = |failure: Failure, late: Option<WaitedOn>| exit_mark(&failure, late.as_ref());
    // Waited on the exit when it stopped.
    assert_eq!(mark(at(R::Timeout, exit.clone()), None), Some(Mark::HeldUp));
    assert_eq!(mark(at(R::Connect, exit.clone()), None), Some(Mark::HeldUp));
    // On the site, or a connection that failed by itself: nothing.
    assert_eq!(mark(at(R::Timeout, site.clone()), None), None);
    assert_eq!(mark(at(R::Connect, None), None), None);
    // Cancelled at the exit: only once it went late there.
    assert_eq!(mark(at(R::Canceled, exit.clone()), None), None);
    assert_eq!(
        mark(at(R::Canceled, exit.clone()), exit.clone()),
        Some(Mark::HeldUp)
    );
    assert_eq!(mark(at(R::Canceled, site.clone()), site.clone()), None);
    // Late at the exit, then a fault of no mark of its own.
    assert_eq!(mark(at(R::Engine, None), exit.clone()), Some(Mark::HeldUp));
    // A mark of its row's own goes first.
    assert_eq!(
        mark(at(R::RateLimited, None), exit.clone()),
        Some(Mark::Slowed)
    );
    assert_eq!(mark(at(R::ProxyConnect, None), exit), Some(Mark::LeftOut));
}

#[test]
fn only_the_sites_refusals_refuse_and_each_one_thing() {
    assert_eq!(row(R::Blocked).refused, Some(Refusal::Visitor));
    assert_eq!(row(R::Captcha).refused, Some(Refusal::Visitor));
    assert_eq!(row(R::ExitRefused).refused, Some(Refusal::Address));
    // A rate limit, an expired session, a page not whole, the site's errors and every fault refuse
    // neither the visitor nor its address.
    for reason in [
        R::RateLimited,
        R::SessionExpired,
        R::SessionUnusable,
        R::NotWhole,
        R::HttpStatus,
        R::NoSuchPage,
        R::ProxyConnect,
        R::Connect,
        R::Timeout,
    ] {
        assert_eq!(row(reason).refused, None, "{reason:?}");
    }
}

#[test]
fn a_rate_limit_slows_the_exit_and_counts_nothing() {
    assert_eq!(
        said(R::RateLimited),
        Said {
            at_its_address: true,
            marks: Some(Mark::Slowed),
            learns: Learns::TurnedAway,
            ..plain(Blame::Site)
        }
    );
}

#[test]
fn an_expired_session_dies_and_is_refused_at_its_age() {
    assert_eq!(
        said(R::SessionExpired),
        Said {
            at_its_address: true,
            kills_session: true,
            learns: Learns::TurnedAway,
            ..plain(Blame::Session)
        }
    );
}

/// Owner, 2026-12-08: a step whose page met a check first leaves its session
/// dead, whatever it ended with; else its failure's row decides.
#[test]
fn a_session_dies_by_its_failures_row_or_a_check_its_page_met_first() {
    let check = crate::model::CheckId::from_static("passes-by-itself");
    assert!(session_dies(None, Some(&check)), "won past a check");
    assert!(!session_dies(None, None), "won, met by no check");
    let blocked = Failure::new(R::Blocked, "x");
    assert!(session_dies(Some(&blocked), None), "its row kills it");
    let late = Failure::new(R::Timeout, "x");
    assert!(!session_dies(Some(&late), None), "its row kills nothing");
    assert!(
        session_dies(Some(&late), Some(&check)),
        "failed past a check: the clearance is gone"
    );
}

#[test]
fn an_unusable_session_dies_and_is_no_evidence() {
    assert_eq!(
        said(R::SessionUnusable),
        Said {
            at_its_address: true,
            kills_session: true,
            learns: Learns::Nothing,
            ..plain(Blame::Session)
        }
    );
}

#[test]
fn a_page_not_whole_is_the_sites_and_leaves_its_kind_out() {
    assert_eq!(
        said(R::NotWhole),
        Said {
            leaves_out: LeavesOut::Kind,
            learns: Learns::NotWhole,
            ..plain(Blame::Site)
        }
    );
}

#[test]
fn a_render_not_made_is_the_services_and_counts_nothing() {
    assert_eq!(
        said(R::RenderFailed),
        Said {
            leaves_out: LeavesOut::Kind,
            learns: Learns::Nothing,
            ..plain(Blame::Service)
        }
    );
}

#[test]
fn the_sites_errors_end_the_task_when_they_are_its_own_reply() {
    let site_error = Said {
        changes_exit: true,
        at_its_address: true,
        ends: "own answer",
        ..plain(Blame::Site)
    };
    assert_eq!(said(R::HttpStatus), site_error);
    assert_eq!(said(R::EmptyBody), site_error);
}

#[test]
fn a_reply_that_is_no_page_leaves_its_kind_out() {
    assert_eq!(
        said(R::NotAPage),
        Said {
            leaves_out: LeavesOut::Kind,
            learns: Learns::Nothing,
            ..plain(Blame::Service)
        }
    );
}

#[test]
fn the_requests_own_end_ends_the_task() {
    let users = Said {
        ends: "task",
        ..plain(Blame::Request)
    };
    for reason in [
        R::NoSuchPage,
        R::NoSuchHost,
        R::ActionMisfit,
        R::BadAddress,
        R::NotMade,
        R::Disallowed,
    ] {
        assert_eq!(said(reason), users, "{reason:?}");
    }
}

#[test]
fn a_host_the_exit_could_not_resolve_changes_the_exit_and_ends_nothing() {
    assert_eq!(
        said(R::ExitDns),
        Said {
            at_its_address: true,
            ..no_answer(Blame::Exit)
        }
    );
}

#[test]
fn no_answer_through_the_exit_changes_the_exit() {
    // The site not reached through the exit: a route in its place at once (owner, 2026-12-08), the
    // exit held up when the step waited on it.
    assert_eq!(
        said(R::Connect),
        Said {
            at_its_address: true,
            marks: Some(Mark::HeldUp),
            ..no_answer(Blame::Exit)
        }
    );
    assert_eq!(said(R::Tls), no_answer(Blame::Site));
    assert_eq!(said(R::SiteActionMisfit), no_answer(Blame::Site));
    assert_eq!(said(R::PageMoved), no_answer(Blame::Site));
    assert_eq!(said(R::Unsolved), no_answer(Blame::Site));
    assert_eq!(said(R::Parser), no_answer(Blame::Service));
    assert_eq!(said(R::Engine), no_answer(Blame::Service));
    assert_eq!(said(R::Internal), no_answer(Blame::Service));
    assert_eq!(said(R::Storage), no_answer(Blame::Service));
    assert_eq!(said(R::Unavailable), no_answer(Blame::Service));
}

#[test]
fn the_exits_proxy_failing_marks_the_exit() {
    let proxy = |mark| Said {
        at_its_address: true,
        marks: Some(mark),
        ..plain(Blame::Exit)
    };
    assert_eq!(said(R::ProxyUnavailable), proxy(Mark::Down));
    assert_eq!(said(R::ProxyConnect), proxy(Mark::LeftOut));
}

#[test]
fn a_timeout_is_the_planners_and_a_stop() {
    assert_eq!(
        said(R::Timeout),
        Said {
            marks: Some(Mark::HeldUp),
            learns: Learns::Stopped,
            ..no_answer(Blame::Planner)
        }
    );
    assert_eq!(
        said(R::NotTaken),
        Said {
            learns: Learns::Nothing,
            ..plain(Blame::Planner)
        }
    );
    assert_eq!(
        said(R::Canceled),
        Said {
            learns: Learns::Stopped,
            ..plain(Blame::Planner)
        }
    );
}

#[test]
fn a_spent_budget_or_a_body_too_large_ends_the_task() {
    assert_eq!(
        said(R::UsageLimit),
        Said {
            ends: "task",
            ..plain(Blame::Planner)
        }
    );
    assert_eq!(
        said(R::TooLarge),
        Said {
            ends: "task",
            ..plain(Blame::Service)
        }
    );
}

#[test]
fn a_warm_state_gone_leaves_its_warm_route_out_and_counts_nothing() {
    assert_eq!(
        said(R::NoParkedPage),
        Said {
            at_its_address: true,
            leaves_out: LeavesOut::WarmRoute,
            learns: Learns::Nothing,
            ..plain(Blame::Planner)
        }
    );
}

#[test]
fn a_stored_page_gone_leaves_the_cached_route_out_and_counts_nothing() {
    assert_eq!(
        said(R::NoStoredPage),
        Said {
            at_its_address: true,
            leaves_out: LeavesOut::CachedRoute,
            learns: Learns::Nothing,
            ..plain(Blame::Planner)
        }
    );
}

#[test]
fn a_scraper_lost_twice_ends_the_task() {
    assert_eq!(
        said(R::Lost),
        Said {
            ends: "after",
            ..plain(Blame::Service)
        }
    );
    let Ends::After(lost) = row(R::Lost).ends else {
        panic!("a limit");
    };
    assert_eq!(lost.most, 2);
    assert_eq!(lost.ended, TaskEnd::Lost);
    assert!((lost.says)(2).contains("lost its scraper 2 times"));
}

#[test]
fn a_row_is_read_of_a_failure_by_its_reason() {
    let failure = Failure::new(R::ExitRefused, "x");
    assert_eq!(failure.blame(), Blame::Exit);
    assert_eq!(of(&failure).refused, Some(Refusal::Address));
}

#[test]
fn a_page_not_whole_is_its_reason_whatever_its_verdict() {
    // Written with no verdict (a page that kept going to other documents), its reason alone says
    // it.
    let mut o = failed(Failure::new(R::NotWhole, "x"));
    assert!(o.verdict.is_none());
    assert!(not_whole(&o));
    o.failure = Some(Failure::new(R::RenderFailed, "x"));
    assert!(!not_whole(&o));
    o.failure = None;
    assert!(!not_whole(&o));
}

#[test]
fn a_task_ends_at_once_for_why_its_reason_says() {
    let ended = |reason| match row(reason).ends {
        Ends::Task(ended) => Some(ended),
        _ => None,
    };
    assert_eq!(ended(R::NoSuchPage), Some(TaskEnd::Request));
    assert_eq!(ended(R::UsageLimit), Some(TaskEnd::Traffic));
    assert_eq!(ended(R::TooLarge), Some(TaskEnd::TooLarge));
    assert_eq!(ended(R::Blocked), None);
}

#[test]
fn the_same_status_through_three_exit_groups_is_the_sites_own_reply() {
    let (a, b, c) = (
        GroupKey::of("a", None),
        GroupKey::of("b", None),
        GroupKey::of("c", None),
    );
    let (a, b, c) = (Some(&a), Some(&b), Some(&c));
    assert_eq!(own_answer(&[(503, a), (503, b)], 5), None);
    assert_eq!(own_answer(&[(503, a), (503, a), (503, b)], 5), None);
    assert_eq!(own_answer(&[(503, a), (500, b), (503, c)], 5), None);
    assert_eq!(
        own_answer(&[(503, a), (503, b), (503, c)], 5).as_deref(),
        Some("the site's own reply: status 503 through 3 exit groups"),
        "a seed of no group is a group of its own"
    );
    // Through every group that serves the site when they are fewer.
    assert!(own_answer(&[(503, a), (503, b)], 2).is_some());
    assert!(own_answer(&[(502, None)], 1).is_some());
    // Whatever the status (2026-12-08: github.com answers `406` to `/sitemap.xml` through every
    // exit), the same one each time.
    assert_eq!(
        own_answer(&[(406, a), (406, b), (406, c)], 5).as_deref(),
        Some("the site's own reply: status 406 through 3 exit groups")
    );
    assert!(own_answer(&[(200, a), (200, b), (200, c)], 5).is_some());
    assert_eq!(own_answer(&[(406, a), (403, b), (406, c)], 5), None);
}

/// 2026-12-08: news.ycombinator.com answered `503` through three ISP seeds of one group in turn,
/// the addresses it rate-limits, and the page had come whole through one of them before: the seeds
/// of one group are no independent witnesses of the site.
#[test]
fn the_seeds_of_one_group_are_one_witness_of_the_site() {
    let isp = GroupKey::of("us-isp-1", Some("isp"));
    let replies = [(503, Some(&isp)), (503, Some(&isp)), (503, Some(&isp))];
    assert_eq!(
        own_answer(&replies, 3),
        None,
        "three exits of one group, other groups serving"
    );
    let (dc, other) = (GroupKey::of("dc-1", Some("dc")), GroupKey::of("solo", None));
    assert_eq!(
        own_answer(
            &[(503, Some(&isp)), (503, Some(&dc)), (503, Some(&other))],
            3
        )
        .as_deref(),
        Some("the site's own reply: status 503 through 3 exit groups")
    );
    assert_eq!(
        own_answer(&[(503, Some(&isp))], 1).as_deref(),
        Some("the site's own reply: status 503, and only one exit group serves the site"),
        "through the one group serving the site"
    );
}

#[test]
fn a_tasks_status_is_its_causes_rows_blame_and_its_end_by_one_rule() {
    let refused = || TaskEnd::Refused { scraper: light_a() };
    let ends = [
        TaskEnd::Deadline,
        TaskEnd::OutOfTime,
        refused(),
        TaskEnd::NoRoute,
        TaskEnd::Traffic,
        TaskEnd::Lost,
        TaskEnd::OwnAnswer,
        TaskEnd::Parse,
        TaskEnd::Request,
        TaskEnd::TooLarge,
        TaskEnd::Closed,
        TaskEnd::Unplanned,
        TaskEnd::Unrecorded,
    ];
    for reason in [
        R::Blocked,
        R::ExitRefused,
        R::SessionExpired,
        R::NoSuchPage,
        R::Timeout,
        R::UsageLimit,
        R::Unavailable,
        R::Engine,
    ] {
        let cause = Failure::new(reason, "x");
        for ended in &ends {
            let want = match (row(reason).blame, ended) {
                (_, TaskEnd::Deadline | TaskEnd::OutOfTime) => 504,
                (Blame::Request, _) => 422,
                (Blame::Site, _) => 502,
                (Blame::Exit | Blame::Session, _) => 503,
                (_, TaskEnd::NoRoute | TaskEnd::Unplanned | TaskEnd::Unrecorded) => 503,
                _ => 500,
            };
            assert_eq!(status(ended, &cause), want, "{ended:?} {reason:?}");
        }
    }
}

#[test]
fn a_rows_blame_is_its_reasons() {
    for reason in [
        R::Blocked,
        R::ExitDns,
        R::SessionUnusable,
        R::NotMade,
        R::Timeout,
        R::Lost,
    ] {
        assert_eq!(row(reason).blame, reason.blame(), "{reason:?}");
    }
}

/// The site refusing the visitor or its address, or limiting its rate, drops the site's token on
/// the rotating seed it went out through: the seed shows the site another address next (routes.md,
/// **A site's token on a rotating seed**). No other end does.
#[test]
fn a_refusal_or_a_rate_limit_drops_the_sites_token_and_nothing_else_does() {
    let drops = [R::Blocked, R::Captcha, R::ExitRefused, R::RateLimited];
    for reason in [
        R::Blocked,
        R::Captcha,
        R::ExitRefused,
        R::RateLimited,
        R::SessionExpired,
        R::SessionUnusable,
        R::NotWhole,
        R::RenderFailed,
        R::HttpStatus,
        R::NoSuchPage,
        R::EmptyBody,
        R::NotAPage,
        R::NoSuchHost,
        R::ExitDns,
        R::Connect,
        R::ProxyUnavailable,
        R::ProxyConnect,
        R::Tls,
        R::Timeout,
        R::NotTaken,
        R::UsageLimit,
        R::NoParkedPage,
        R::NoStoredPage,
        R::Canceled,
        R::ActionMisfit,
        R::SiteActionMisfit,
        R::PageMoved,
        R::Unsolved,
        R::BadAddress,
        R::NotMade,
        R::Disallowed,
        R::Parser,
        R::Storage,
        R::Unavailable,
        R::TooLarge,
        R::Engine,
        R::Lost,
        R::Internal,
    ] {
        assert_eq!(
            row(reason).drops_site_token,
            drops.contains(&reason),
            "{reason:?}"
        );
    }
}

/// The token a step's end drops is the one its step went out with, on its seed and site; a step
/// with none (through any other seed) drops nothing, nor does one that ended well.
#[test]
fn the_token_dropped_is_the_one_the_step_went_out_with() {
    let mut o = failed(Failure::new(R::Blocked, "x"));
    assert_eq!(site_token_drop(&o), None, "no seed, no token");
    o.proxy_id = Some("rot".into());
    assert_eq!(
        site_token_drop(&o),
        None,
        "through a seed with no site token"
    );
    o.site_token = Some("t1".into());
    assert_eq!(
        site_token_drop(&o),
        Some(TokenDrop {
            origin: "https://a.example".into(),
            address: ExitAddress::through("rot", "t1"),
        })
    );
    o.failure = Some(Failure::new(R::Timeout, "x"));
    assert_eq!(site_token_drop(&o), None, "an end that drops nothing");
    o.failure = None;
    assert_eq!(site_token_drop(&o), None, "a step that went well");
}
