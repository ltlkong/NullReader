use super::*;

#[test]
fn failure_message_has_no_proxy_credentials() {
    let f = Failure::new(
        FailureReason::ProxyConnect,
        "proxy http://user:secret@p.example:8080 refused",
    );
    assert_eq!(f.message, "proxy http://***@p.example:8080 refused");
    assert!(!f.message.contains("user") && !f.message.contains("secret"));
    let f = Failure::internal("panic: bad url socks5://u:p@h:1");
    assert!(!f.message.contains("u:p"));
}

#[test]
fn a_failures_blame_follows_from_its_reason() {
    use FailureReason as R;
    let cases = [
        (R::Blocked, Blame::Site),
        (R::NotWhole, Blame::Site),
        (R::ExitRefused, Blame::Exit),
        (R::RateLimited, Blame::Site),
        (R::ExitDns, Blame::Exit),
        (R::Connect, Blame::Exit),
        (R::SessionExpired, Blame::Session),
        (R::SessionUnusable, Blame::Session),
        (R::NoSuchHost, Blame::Request),
        (R::NoSuchPage, Blame::Request),
        (R::ActionMisfit, Blame::Request),
        (R::Timeout, Blame::Planner),
        (R::NotTaken, Blame::Planner),
        (R::UsageLimit, Blame::Planner),
        (R::NoParkedPage, Blame::Planner),
        (R::NoStoredPage, Blame::Planner),
        (R::RenderFailed, Blame::Service),
        (R::Lost, Blame::Service),
        (R::Internal, Blame::Service),
    ];
    for (reason, blame) in cases {
        assert_eq!(Failure::new(reason, "x").blame(), blame, "{reason:?}");
    }
}

#[test]
fn a_failure_is_written_without_its_blame() {
    let f = Failure::new(FailureReason::SessionExpired, "x");
    let written = serde_json::to_value(&f).unwrap();
    assert_eq!(written["reason"], "session_expired");
    assert!(written.get("blame").is_none());
}
