use nr_shared::model::Blame;

use super::*;

fn at(proxy: bool) -> Attempt {
    Attempt {
        used_proxy: proxy,
        exit_seed: proxy,
        used_session: false,
        session_proven: false,
        for_page: true,
    }
}

#[test]
fn a_connection_that_could_not_be_made_or_broke_is_the_exits() {
    for kind in [NetError::Connect, NetError::Reset, NetError::Body] {
        for proxy in [false, true] {
            let f = network(kind, "refused", at(proxy));
            assert_eq!(f.reason, FailureReason::Connect, "{kind:?}");
            assert_eq!(f.blame(), Blame::Exit);
        }
    }
    let f = network(NetError::ProxyConnect, "403", at(true));
    assert_eq!(f.reason, FailureReason::ProxyConnect);
    let f = network(NetError::ProxyUnavailable, "407", at(true));
    assert_eq!(f.reason, FailureReason::ProxyUnavailable);
    assert_eq!(f.blame(), Blame::Exit);
}

#[test]
fn a_name_that_does_not_resolve_is_the_requests_directly_and_the_exits_through_a_proxy() {
    let f = network(NetError::Dns, "nxdomain", at(false));
    assert_eq!(
        (f.reason, f.blame()),
        (FailureReason::NoSuchHost, Blame::Request)
    );
    let f = network(NetError::Dns, "nxdomain", at(true));
    assert_eq!((f.reason, f.blame()), (FailureReason::ExitDns, Blame::Exit));
}

#[test]
fn a_timeout_is_the_planners_waiting_on_the_site() {
    for proxy in [false, true] {
        let f = network(NetError::Timeout, "t", at(proxy));
        assert_eq!(
            (f.reason, f.blame(), f.waited_on.as_deref()),
            (
                FailureReason::Timeout,
                Blame::Planner,
                Some(&WaitedOn::Site)
            )
        );
    }
}

#[test]
fn what_the_site_answered_below_a_reply_is_the_sites_whatever_the_way() {
    for kind in [NetError::Redirects, NetError::Credentials] {
        for proxy in [false, true] {
            let f = network(kind, "x", at(proxy));
            assert_eq!(f.reason, FailureReason::HttpStatus, "{kind:?}");
        }
    }
    assert_eq!(
        network(NetError::Tls, "handshake", at(true)).reason,
        FailureReason::Tls
    );
    let f = network(NetError::Request, "no host", at(true));
    assert_eq!(
        (f.reason, f.blame()),
        (FailureReason::BadAddress, Blame::Request)
    );
}

#[test]
fn a_failure_the_tool_tells_nothing_of_is_the_engines_saying_what_it_said() {
    let f = network(NetError::Unknown, "something odd", at(true));
    assert_eq!(
        (f.reason, f.blame(), f.message.as_str()),
        (FailureReason::Engine, Blame::Service, "something odd")
    );
}
