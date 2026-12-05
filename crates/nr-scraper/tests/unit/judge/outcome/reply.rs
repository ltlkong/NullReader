use super::*;
use crate::judge::Judge;
use http::HeaderValue;
use nr_shared::model::Blame;

/// `session`: a session that got whole pages before was applied.
fn at(proxy: bool, session: bool) -> Attempt {
    Attempt {
        used_proxy: proxy,
        exit_seed: proxy,
        used_session: session,
        session_proven: session,
        for_page: true,
    }
}

fn background() -> Attempt {
    Attempt {
        for_page: false,
        ..at(false, false)
    }
}

fn judged(means: Means, check: Option<&str>, vendor: Option<&str>) -> Judgement {
    crate::judge::judges::judgement(means, check, vendor)
}

fn judge() -> Judge {
    crate::judge::judges::base()
}

fn outcome(
    status: u16,
    headers: &HeaderMap,
    judgement: Option<&Judgement>,
    blank: bool,
    a: Attempt,
) -> Result<Answer, Failure> {
    judge().outcome(
        Replied {
            status,
            headers,
            judgement,
            blank,
            unshown: None,
        },
        a,
    )
}

fn failure(
    status: u16,
    headers: &HeaderMap,
    judgement: Option<&Judgement>,
    blank: bool,
    a: Attempt,
) -> Failure {
    outcome(status, headers, judgement, blank, a).expect_err("a failure")
}

fn classify(status: u16, judgement: Option<Judgement>, a: Attempt) -> Option<FailureReason> {
    outcome(status, &HeaderMap::new(), judgement.as_ref(), false, a)
        .err()
        .map(|f| f.reason)
}

#[test]
fn a_step_for_the_page_succeeds_only_with_the_page_judged_whole() {
    use FailureReason as R;
    // Every judgement of a page with a success status, for a step for the page and for a background
    // session step.
    let table = [
        (Means::Challenged, Some(R::Blocked), true),
        (Means::Blocked, Some(R::Blocked), true),
        (Means::AddressDenied, Some(R::Blocked), true),
        (Means::RateLimited, Some(R::RateLimited), true),
        (Means::Refused, Some(R::Blocked), true),
        (Means::NotFound, Some(R::NoSuchPage), false),
        (Means::SentHome, Some(R::HttpStatus), false),
        (Means::Error, Some(R::HttpStatus), false),
        (Means::Incomplete, Some(R::NotWhole), false),
    ];
    assert_eq!(table.len(), Means::ALL.len(), "every judgement");
    for status in [200, 203, 299] {
        let whole = |a| outcome(status, &HeaderMap::new(), None, false, a);
        assert_eq!(whole(at(false, false)), Ok(Answer::Page), "whole");
        assert_eq!(whole(background()), Ok(Answer::Page), "whole");
        for (means, page, fails_background) in table {
            let judgement = || Some(judged(means, None, None));
            assert_eq!(
                classify(status, judgement(), at(false, false)),
                page,
                "{means:?}"
            );
            let background = classify(status, judgement(), background());
            assert_eq!(background.is_some(), fails_background, "{means:?}");
        }
    }
    let f = failure(
        200,
        &HeaderMap::new(),
        Some(&judged(Means::SentHome, None, None)),
        false,
        at(false, false),
    );
    assert_eq!(
        f.message,
        "the site answered with its home page instead of the page asked for (status 200, rule `r`)"
    );
}

#[test]
fn empty_body() {
    let f = failure(200, &HeaderMap::new(), None, true, at(false, false));
    assert_eq!(
        (f.reason, f.blame()),
        (FailureReason::EmptyBody, Blame::Site)
    );
}

#[test]
fn challenge_names_its_vendor_and_check_and_blames_the_session() {
    let page = judged(Means::Challenged, Some("one-button"), Some("vendor-a"));
    let f = failure(403, &HeaderMap::new(), Some(&page), false, at(false, false));
    assert_eq!((f.reason, f.blame()), (FailureReason::Blocked, Blame::Site));
    assert_eq!(f.vendor.as_deref(), Some("vendor-a"));
    assert_eq!(
        f.check.as_deref().map(nr_shared::model::CheckId::as_str),
        Some("one-button")
    );
    assert_eq!(f.retry_after_ms, None);
    assert_eq!(
        f.message,
        "vendor-a challenged (one-button) (status 403, rule `r`)"
    );
    let f = failure(403, &HeaderMap::new(), Some(&page), false, at(true, true));
    assert_eq!(
        (f.reason, f.blame()),
        (FailureReason::SessionExpired, Blame::Session)
    );
    assert!(f.message.starts_with("session expired: "), "{}", f.message);
}

#[test]
fn a_session_that_never_got_a_page_did_not_expire_the_site_refused() {
    let fresh = Attempt {
        session_proven: false,
        ..at(false, true)
    };
    let challenge = || Some(judged(Means::Challenged, Some("passes-by-itself"), None));
    assert_eq!(
        classify(200, challenge(), fresh),
        Some(FailureReason::Blocked)
    );
    assert_eq!(
        classify(
            403,
            None,
            Attempt {
                exit_seed: true,
                ..fresh
            }
        ),
        Some(FailureReason::Blocked)
    );
    let f = failure(200, &HeaderMap::new(), challenge().as_ref(), false, fresh);
    assert!(!f.message.starts_with("session expired"), "{}", f.message);
}

#[test]
fn a_person_to_ask_is_a_captcha() {
    for (check, reason) in [
        ("captcha", FailureReason::Captcha),
        ("one-button", FailureReason::Blocked),
        ("choose-market", FailureReason::Blocked),
        ("passes-by-itself", FailureReason::Blocked),
    ] {
        assert_eq!(
            classify(
                200,
                Some(judged(Means::Challenged, Some(check), None)),
                at(true, false)
            ),
            Some(reason),
            "{check}"
        );
    }
}

#[test]
fn blocked_is_the_sites_whatever_the_exit() {
    let page = || Some(judged(Means::Blocked, None, Some("vendor-a")));
    assert_eq!(
        classify(200, page(), at(true, false)),
        Some(FailureReason::Blocked)
    );
    assert_eq!(
        classify(200, page(), at(false, false)),
        Some(FailureReason::Blocked)
    );
    assert_eq!(
        classify(200, page(), at(true, true)),
        Some(FailureReason::SessionExpired)
    );
}

#[test]
fn only_an_address_denied_through_a_seed_blames_the_exit() {
    let page = || Some(judged(Means::AddressDenied, None, Some("vendor-a")));
    let f = failure(
        403,
        &HeaderMap::new(),
        page().as_ref(),
        false,
        at(true, false),
    );
    assert_eq!(
        (f.reason, f.blame()),
        (FailureReason::ExitRefused, Blame::Exit)
    );
    assert_eq!(f.vendor.as_deref(), Some("vendor-a"), "its vendor carried");
    assert_eq!(
        classify(403, page(), at(false, false)),
        Some(FailureReason::Blocked),
        "out directly: the site's"
    );
    assert_eq!(
        classify(403, page(), at(true, true)),
        Some(FailureReason::SessionExpired),
        "a proven session refused: it expired"
    );
}

#[test]
fn rate_limits_carry_retry_after() {
    let f = failure(
        200,
        &HeaderMap::new(),
        Some(&judged(Means::RateLimited, None, Some("vendor-b"))),
        false,
        at(true, true),
    );
    assert_eq!(
        (f.reason, f.blame(), f.retry_after_ms),
        (FailureReason::RateLimited, Blame::Site, Some(9_000))
    );
    assert_eq!(
        classify(429, None, at(false, true)),
        Some(FailureReason::RateLimited)
    );
}

#[test]
fn refusals_and_not_found_keep_the_status_mapping() {
    let refused = || Some(judged(Means::Refused, None, None));
    assert_eq!(
        classify(403, refused(), at(true, false)),
        Some(FailureReason::Blocked)
    );
    assert_eq!(
        classify(403, refused(), at(true, true)),
        Some(FailureReason::SessionExpired)
    );
    assert_eq!(
        classify(401, refused(), at(false, false)),
        Some(FailureReason::HttpStatus)
    );
    // A `408` among them: the site gave up waiting on the request.
    for status in [405, 408, 418, 451, 460, 499] {
        assert_eq!(
            classify(status, None, at(false, false)),
            Some(FailureReason::HttpStatus),
            "{status}"
        );
    }
    for status in [404, 410, 414] {
        assert_eq!(
            classify(status, None, at(false, false)),
            Some(FailureReason::NoSuchPage),
            "{status}"
        );
    }
    assert_eq!(
        classify(503, refused(), at(false, false)),
        Some(FailureReason::HttpStatus)
    );
    assert_eq!(
        classify(301, None, at(false, false)),
        Some(FailureReason::HttpStatus)
    );
}

#[test]
fn the_sites_own_404_is_its_answer_to_a_step_for_the_page() {
    let not_found = || Some(judged(Means::NotFound, None, None));
    let page = |status, judgement: Option<Judgement>, blank, a| {
        outcome(status, &HeaderMap::new(), judgement.as_ref(), blank, a)
    };
    for a in [at(false, false), at(true, false), at(true, true)] {
        assert_eq!(page(404, not_found(), false, a), Ok(Answer::NotFound));
    }
    assert!(delivered(404, not_found().as_ref()) && delivered(200, None));

    // A check or a block sent with the status is no answer of the site.
    for (means, reason) in [
        (Means::Challenged, FailureReason::Blocked),
        (Means::Blocked, FailureReason::Blocked),
        (Means::RateLimited, FailureReason::RateLimited),
    ] {
        let judgement = Some(judged(means, None, Some("vendor-a")));
        assert!(!delivered(404, judgement.as_ref()), "{means:?}");
        let f = page(404, judgement, false, at(false, false)).unwrap_err();
        assert_eq!(f.reason, reason, "{means:?}");
    }
    // Nor is a page withheld, a body of nothing, or another status that says the same.
    let user = Some(FailureReason::NoSuchPage);
    let failed =
        |status, judgement, blank, a| page(status, judgement, blank, a).err().map(|f| f.reason);
    let refused = Some(judged(Means::Refused, None, None));
    assert!(!delivered(404, refused.as_ref()));
    assert_eq!(failed(404, refused, false, at(false, false)), user);
    assert_eq!(failed(404, not_found(), true, at(false, false)), user);
    assert!(!delivered(410, not_found().as_ref()));
    assert_eq!(failed(410, not_found(), false, at(false, false)), user);
    assert!(!delivered(200, not_found().as_ref()));
    assert_eq!(failed(200, not_found(), false, at(false, false)), user);
    // A background session step is not there for the page.
    assert_eq!(failed(404, not_found(), false, background()), user);
}

#[test]
fn local_seed_takes_ip_blame_but_not_transport_blame() {
    let local = Attempt {
        used_proxy: false,
        exit_seed: true,
        used_session: false,
        session_proven: false,
        for_page: true,
    };
    assert_eq!(classify(429, None, local), Some(FailureReason::RateLimited));
    let mut h = HeaderMap::new();
    h.insert("proxy-status", HeaderValue::from_static("error"));
    let f = failure(502, &h, None, false, local);
    assert_eq!(f.reason, FailureReason::HttpStatus);
}

#[test]
fn proxy_errors() {
    assert_eq!(
        classify(407, None, at(true, false)),
        Some(FailureReason::ProxyUnavailable)
    );
    for (name, by_proxy) in [
        ("proxy-status", true),
        ("x-proxy-error", true),
        ("x-proxy-status-of-ours", false),
        ("via", false),
    ] {
        let mut headers = HeaderMap::new();
        headers.insert(name, HeaderValue::from_static("error=connection_refused"));
        for status in [502, 504] {
            let f = failure(status, &headers, None, false, at(true, false));
            // The way to the site broke, as the proxy reports it.
            let reason = if by_proxy {
                FailureReason::Connect
            } else {
                FailureReason::HttpStatus
            };
            assert_eq!(f.reason, reason, "{name}");
        }
        let f = failure(503, &headers, None, false, at(true, false));
        assert_eq!(
            f.reason,
            FailureReason::HttpStatus,
            "{name}: the origin's status"
        );
    }
}

#[test]
fn a_page_withheld_from_a_probe_is_its_session_refused() {
    let probe = Attempt {
        used_session: true,
        session_proven: true,
        for_page: false,
        ..at(false, false)
    };
    let refused = Some(judged(Means::Refused, None, None));
    assert_eq!(
        classify(200, refused.clone(), probe),
        Some(FailureReason::SessionExpired)
    );
    // A background step that carries no session: the site refused the visit.
    assert_eq!(
        classify(200, refused, background()),
        Some(FailureReason::Blocked)
    );
    // What the page itself is says nothing of the session.
    let incomplete = Some(judged(Means::Incomplete, None, None));
    assert_eq!(classify(200, incomplete, probe), None);
}

/// A reply its scraper does not take is no page with a success status, its scraper's to fail,
/// whatever else is known of it.
#[test]
fn a_reply_its_scraper_does_not_take_is_no_page() {
    let headers = HeaderMap::new();
    let replied = |status, judgement| Replied {
        status,
        headers: &headers,
        judgement,
        blank: true,
        unshown: Some("pdf"),
    };
    let failure = judge()
        .outcome(replied(200, None), at(true, false))
        .expect_err("no page");
    assert_eq!(
        (failure.reason, failure.blame()),
        (FailureReason::NotAPage, Blame::Service)
    );
    assert!(
        failure.message.contains("the reply came as pdf"),
        "{}",
        failure.message
    );
    let refused = judged(Means::Blocked, None, None);
    let blocked = judge()
        .outcome(replied(200, Some(&refused)), at(true, false))
        .expect_err("refused");
    assert_eq!(
        blocked.reason,
        FailureReason::Blocked,
        "a refusal comes first"
    );
    let missing = judge()
        .outcome(replied(404, None), at(true, false))
        .expect_err("the site's status");
    assert_eq!(missing.reason, FailureReason::NoSuchPage);
}

/// A document the page went to that the site answered with a status and nothing to show, after a
/// check it did not pass.
#[test]
fn a_document_with_no_page_after_a_check_is_the_checks_refusal() {
    let went = WentTo {
        status: 405,
        proxy_wrote: false,
        before: Some(Before {
            status: 403,
            judgement: judged(Means::Challenged, Some("one-button"), Some("vendor-a")),
        }),
    };
    let f = went_to(&went, at(true, false));
    assert_eq!((f.reason, f.blame()), (FailureReason::Blocked, Blame::Site));
    assert_eq!(f.vendor.as_deref(), Some("vendor-a"));
    assert_eq!(
        f.check.as_deref().map(nr_shared::model::CheckId::as_str),
        Some("one-button")
    );
    assert_eq!(
        f.message,
        "what the page showed before it: vendor-a challenged (one-button) (status 403, rule `r`)"
    );
    // A session that got whole pages before expired, as on any refusal.
    let f = went_to(&went, at(true, true));
    assert_eq!(f.reason, FailureReason::SessionExpired);
    // A check only a person passes is a captcha.
    let captcha = WentTo {
        before: Some(Before {
            status: 200,
            judgement: judged(Means::Challenged, Some("captcha"), None),
        }),
        ..went
    };
    assert_eq!(
        went_to(&captcha, at(false, false)).reason,
        FailureReason::Captcha
    );
}

/// A document the page went to that the site answered with a status and nothing to show, after a
/// page judged whole (or no failure by itself), is a reply with that status and no body, to an
/// address the page went to by itself.
#[test]
fn a_document_with_no_page_after_a_whole_page_is_its_status() {
    let after = |status, before: Option<Judgement>| {
        went_to(
            &WentTo {
                status,
                proxy_wrote: false,
                before: before.map(|judgement| Before {
                    status: 200,
                    judgement,
                }),
            },
            at(false, false),
        )
    };
    for (status, reason) in [
        (404, FailureReason::HttpStatus),
        (410, FailureReason::HttpStatus),
        (405, FailureReason::HttpStatus),
        (500, FailureReason::HttpStatus),
        (403, FailureReason::Blocked),
        (429, FailureReason::RateLimited),
        (200, FailureReason::EmptyBody),
    ] {
        let f = after(status, None);
        assert_eq!(f.reason, reason, "{status}");
        assert_eq!(f.vendor, None);
        assert_eq!(f.check, None);
    }
    assert_eq!(after(500, None).message, "http status 500");
    // A page judged otherwise but by a failure of its own leaves the status to decide.
    let incomplete = judged(Means::Incomplete, None, None);
    assert_eq!(
        after(404, Some(incomplete)).reason,
        FailureReason::HttpStatus
    );
}

/// A reply the proxy wrote is none of the site's, whatever the page showed before.
#[test]
fn a_document_with_no_page_the_proxy_wrote_is_the_exits() {
    let went = |status, proxy_wrote| WentTo {
        status,
        proxy_wrote,
        before: Some(Before {
            status: 403,
            judgement: judged(Means::Challenged, Some("one-button"), Some("vendor-a")),
        }),
    };
    for status in [502, 504] {
        let f = went_to(&went(status, true), at(true, false));
        assert_eq!((f.reason, f.blame()), (FailureReason::Connect, Blame::Exit));
        assert_eq!(f.vendor, None);
        // Out directly, or written by the site: the site's.
        assert_eq!(
            went_to(&went(status, true), at(false, false)).reason,
            FailureReason::Blocked
        );
        assert_eq!(
            went_to(&went(status, false), at(true, false)).reason,
            FailureReason::Blocked
        );
    }
    assert_eq!(
        went_to(&went(407, false), at(true, false)).reason,
        FailureReason::ProxyUnavailable
    );
}
