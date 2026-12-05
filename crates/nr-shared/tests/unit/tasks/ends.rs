use crate::model::made_up_kinds::light_a;
use crate::model::{
    Blame, Failure, FailureReason as R, Refusal, SiteKeys, StepRecord, TaskEnd, Timings,
};

use super::*;

/// A light step that failed with `failure`, its page not judged.
fn failed(failure: Failure) -> StepRecord {
    StepRecord {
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
        sticky_session: false,
        state: crate::model::RouteState::New,
        identity: None,
        http_status: Some(200),
        verdict: None,
        failure: Some(failure),
        timings: Timings::default(),
        bytes: 0,
        traffic_bytes: 0,
        page_opened: false,
        answer: None,
        artifacts: Vec::new(),
        document: None,
        session_captured: None,
        capture_failure: None,
        requests: None,
        not_made: Vec::new(),
    }
}

/// What a row says, in short, to compare rows by, with the blame its reason has.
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
    status: u16,
}

fn said(reason: FailureReason) -> Said {
    let row = row(reason);
    Said {
        blame: reason.blame(),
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
        status: row.status,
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
        status: 500,
    }
}

/// The next route goes through another exit: no answer through it, or a fault on the way.
fn no_answer(blame: Blame, status: u16) -> Said {
    Said {
        changes_exit: true,
        status,
        ..plain(blame)
    }
}

#[test]
fn the_site_turning_the_visitor_away_refuses_the_visitor() {
    let refused = Said {
        at_its_address: true,
        refused: Some(Refusal::Visitor),
        kills_session: true,
        learns: Learns::TurnedAway,
        status: 502,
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
            kills_session: true,
            learns: Learns::TurnedAway,
            status: 502,
            ..plain(Blame::Exit)
        }
    );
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
            status: 502,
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
            status: 502,
            ..plain(Blame::Session)
        }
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
            status: 502,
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
            status: 502,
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
        status: 502,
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
        status: 422,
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
            ..no_answer(Blame::Exit, 502)
        }
    );
}

#[test]
fn no_answer_through_the_exit_changes_the_exit() {
    assert_eq!(said(R::Connect), no_answer(Blame::Exit, 502));
    assert_eq!(said(R::Tls), no_answer(Blame::Site, 502));
    assert_eq!(said(R::SiteActionMisfit), no_answer(Blame::Site, 502));
    assert_eq!(said(R::PageMoved), no_answer(Blame::Site, 502));
    assert_eq!(said(R::Unsolved), no_answer(Blame::Site, 502));
    assert_eq!(said(R::Parser), no_answer(Blame::Service, 500));
    assert_eq!(said(R::Engine), no_answer(Blame::Service, 500));
    assert_eq!(said(R::Internal), no_answer(Blame::Service, 500));
    assert_eq!(said(R::Storage), no_answer(Blame::Service, 503));
    assert_eq!(said(R::Unavailable), no_answer(Blame::Service, 503));
}

#[test]
fn the_exits_proxy_failing_marks_the_exit() {
    let proxy = |mark| Said {
        at_its_address: true,
        marks: Some(mark),
        status: 502,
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
            learns: Learns::Stopped,
            ..no_answer(Blame::Planner, 504)
        }
    );
    assert_eq!(
        said(R::NotTaken),
        Said {
            learns: Learns::Nothing,
            status: 504,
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
fn the_same_server_error_through_three_exits_is_the_sites_own_reply() {
    let a = Some("a");
    let (b, c) = (Some("b"), Some("c"));
    assert_eq!(own_answer(&[(503, a), (503, b)], 5), None);
    assert_eq!(own_answer(&[(503, a), (503, a), (503, b)], 5), None);
    assert_eq!(own_answer(&[(503, a), (500, b), (503, c)], 5), None);
    assert_eq!(
        own_answer(&[(503, a), (503, b), (503, c)], 5).as_deref(),
        Some("the site's own reply: status 503 through 3 exits")
    );
    // Through every exit that serves the site when they are fewer.
    assert!(own_answer(&[(503, a), (503, b)], 2).is_some());
    assert!(own_answer(&[(502, None)], 1).is_some());
    // Only a server error is.
    assert_eq!(own_answer(&[(403, a), (403, b), (403, c)], 5), None);
}
