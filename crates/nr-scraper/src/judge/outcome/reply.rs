//! A judged reply: the failure it is, or what it is to the step that got
//! it, from its status, its headers, its judgement, whether its body was
//! blank and whether its scraper takes its kind.
//!
//! The one rule of success: a step for the page ([`Attempt::for_page`])
//! succeeds only if the page is judged whole, or is the site's own answer
//! that there is no such page ([`Answer::NotFound`]). Any other judgement
//! of it is a failure, with a success status too. A background session
//! step is there for the session: a challenge, a block, an address denied,
//! a rate limit or a page withheld from it (`refused`) fails it, and
//! otherwise its status decides ([`needs`]). A failure of a reply that was
//! judged carries the judgement's vendor and check, whatever made it.

use http::HeaderMap;
pub use nr_shared::model::Answer;
use nr_shared::model::{Failure, FailureReason, Means};

use super::Attempt;
use crate::judge::compile::Lists;
use crate::judge::judging::Judgement;
use crate::judge::seed::Passes;

/// What is known of a reply once it is judged.
#[derive(Debug, Clone, Copy)]
pub struct Replied<'a> {
    /// Its status.
    pub status: u16,
    /// Its headers.
    pub headers: &'a HeaderMap,
    /// Its judgement (`None`: the page is whole).
    pub judgement: Option<&'a Judgement>,
    /// The whole body was read and is only white space.
    pub blank: bool,
    /// The kind of a reply its scraper does not take (one it does not
    /// declare: a PDF a browser shows in its viewer, a download), its
    /// body unread; none for one it takes. With a success status it is no
    /// page to the step.
    pub unshown: Option<&'a str>,
}

/// Whether a step for the page delivers a page so judged, replied with
/// `status`: one judged whole, or the site's own answer that there is no
/// such page. What a tool makes of a page (an image of it) it makes only
/// of one that is delivered.
pub fn delivered(status: u16, judgement: Option<&Judgement>) -> bool {
    judgement.is_none_or(|j| sites_not_found(status, j))
}

/// The site itself says, with the status for it, that the page does not
/// exist. A challenge or a block sent with a `404` outranks it as a
/// judgement, and a `410` is no page to deliver.
fn sites_not_found(status: u16, judgement: &Judgement) -> bool {
    status == 404 && judgement.means == Means::NotFound
}

/// The kinds of refusal, for what a refusal is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Refusal {
    /// A check: `captcha` when only a person passes it.
    Challenge { by_a_person: bool },
    /// The site denied the visit.
    Denied,
    /// The site said it denies the address the visit came from (a rule
    /// that means `address-denied`).
    AddressDenied,
}

/// What a refusal most plausibly is. A site that refuses a pooled session
/// that got whole pages before is refusing the session: it expired. One
/// that never did says nothing about the session's age: the site refused
/// the visit, as without one (the session is dropped all the same, its
/// reason's row). A denial the site says is of the address, through an
/// exit a seed chose (the `local` seed too: it is this machine's
/// address), is the exit's address turned away; one going out directly,
/// and every other denial, is the site's anti-bot posture: blocked.
fn refusal(kind: Refusal, at: Attempt) -> FailureReason {
    match kind {
        _ if at.used_session && at.session_proven => FailureReason::SessionExpired,
        Refusal::AddressDenied if at.exit_seed => FailureReason::ExitRefused,
        Refusal::AddressDenied | Refusal::Denied | Refusal::Challenge { by_a_person: false } => {
            FailureReason::Blocked
        }
        Refusal::Challenge { by_a_person: true } => FailureReason::Captcha,
    }
}

/// The reason of the failure a judgement makes by itself, whatever the step
/// is for: a challenge, a block, an address denied or a rate limit. Any other
/// judgement makes none: it leaves the status to decide, or [`unwhole`] for a
/// step for the page.
///
/// The one reading of a judged page's refusal: a reply's failure
/// ([`reply`]), a page that went to a document without one ([`went_to`]), and
/// the page a step was stopped on (`StepRecord::stopped_on`, 2026-12-08: logic
/// fix: learning read a stopped step's page by a mapping of its own, so an
/// address denied out directly, or a check a proven session met, counted
/// otherwise than on a step that ended on the same page).
pub fn judged_reason(judgement: &Judgement, at: Attempt) -> Option<FailureReason> {
    Some(match judgement.means {
        // A check only a person gets past is a captcha.
        Means::Challenged => refusal(
            Refusal::Challenge {
                by_a_person: judgement.check.as_ref().map(|c| c.passes) == Some(Passes::ByAPerson),
            },
            at,
        ),
        Means::Blocked => refusal(Refusal::Denied, at),
        Means::AddressDenied => refusal(Refusal::AddressDenied, at),
        // A rate limit is the exit's, whatever the step carried.
        Means::RateLimited => FailureReason::RateLimited,
        Means::Refused | Means::NotFound | Means::SentHome | Means::Error | Means::Incomplete => {
            return None;
        }
    })
}

/// The failure a judgement makes by itself ([`judged_reason`]).
fn judged_failure(judgement: &Judgement, status: u16, at: Attempt) -> Option<Failure> {
    let reason = judged_reason(judgement, at)?;
    // A challenge on a request that carried a previously working session
    // means the session expired, not that the site got harder.
    let prefix = if reason == FailureReason::SessionExpired {
        "session expired: "
    } else {
        ""
    };
    let check = judgement
        .check
        .as_ref()
        .map_or_default(|c| format!(" ({})", c.id));
    let mut failure = Failure::new(
        reason,
        format!(
            "{prefix}{} {}{check} (status {status}, rule `{}`)",
            judgement.vendor.as_deref().unwrap_or("site"),
            judgement.means.as_str(),
            judgement.rule
        ),
    );
    if judgement.means == Means::RateLimited {
        failure.retry_after_ms = judgement.retry_after_ms;
    }
    Some(failure)
}

/// The failure of a page that answered with a success status but is not
/// the page asked for, by its judgement: each the failure its status would
/// make when the site says so with one (a refusal as a 403, a page that
/// does not exist as a 410, an error page as a 5xx), and a page whose
/// content is not all there as a page not whole (a light scraper's
/// document; a page still loading when its time ran out fails in its
/// engine, with how long it had).
fn unwhole(judgement: &Judgement, status: u16, at: Attempt) -> Option<Failure> {
    let (reason, what) = match judgement.means {
        Means::Refused => (refusal(Refusal::Denied, at), "the page is withheld"),
        Means::NotFound => (
            FailureReason::NoSuchPage,
            "the site says the page does not exist",
        ),
        Means::SentHome => (
            FailureReason::HttpStatus,
            "the site answered with its home page instead of the page asked for",
        ),
        Means::Error => (
            FailureReason::HttpStatus,
            "the page is the site's error page",
        ),
        Means::Incomplete => (
            FailureReason::NotWhole,
            "the page's content is not all there",
        ),
        // Failures by themselves, whatever the status (`judged_failure`).
        Means::Challenged | Means::Blocked | Means::AddressDenied | Means::RateLimited => {
            return None;
        }
    };
    Some(Failure::new(
        reason,
        format!("{what} (status {status}, rule `{}`)", judgement.rule),
    ))
}

/// Whether the step that made the attempt `at` fails on a page with a
/// success status so judged ([`unwhole`]): a step for the page on every
/// judgement, a background session step only on a page withheld from it,
/// which refused its session. Any other
/// judgement is of the page, which a background step is not there for.
fn needs(judgement: &Judgement, at: Attempt) -> bool {
    at.for_page || judgement.means == Means::Refused
}

/// What `replied` is to the step that made the attempt `at`: its failure,
/// carrying the judgement's vendor and check when the reply was judged, or
/// what the step has in it (see the module). `lists` name the headers only
/// a proxy writes.
pub(crate) fn reply(lists: &Lists, replied: Replied<'_>, at: Attempt) -> Result<Answer, Failure> {
    let judgement = replied.judgement;
    answer(lists, replied, at).map_err(|failure| match judgement {
        Some(judgement) => carrying(failure, judgement),
        None => failure,
    })
}

/// `failure`, of a reply so judged, carrying the judgement's vendor and
/// check.
fn carrying(mut failure: Failure, judgement: &Judgement) -> Failure {
    failure.vendor.clone_from(&judgement.vendor);
    failure.check = judgement.check.as_ref().map(|c| Box::new(c.id.clone()));
    failure
}

fn answer(lists: &Lists, replied: Replied<'_>, at: Attempt) -> Result<Answer, Failure> {
    let Replied {
        status,
        headers,
        judgement,
        blank,
        unshown,
    } = replied;
    // Proxies report their own failure to reach the site as 502/504.
    let by_proxy =
        matches!(status, 502 | 504) && at.used_proxy && is_proxy_generated(lists, headers);
    if status == 407 {
        return Err(no_page(status, judgement, at, by_proxy, true));
    }
    if let Some(failure) = judgement.and_then(|j| judged_failure(j, status, at)) {
        return Err(failure);
    }
    if let Some(kind) = unshown
        && (200..=299).contains(&status)
    {
        return Err(Failure::new(
            FailureReason::NotAPage,
            format!(
                "the reply came as {kind}, which this scraper does not take as a page (status {status})"
            ),
        ));
    }
    match status {
        200..=299 if !blank => match judgement.filter(|j| needs(j, at)) {
            Some(j) => unwhole(j, status, at).map_or(Ok(Answer::Page), Err),
            None => Ok(Answer::Page),
        },
        // The site's own page for an address that does not exist is its
        // answer to the step: delivered, not failed. One with no body is
        // no page to deliver.
        404 if at.for_page && !blank && judgement.is_some_and(|j| sites_not_found(status, j)) => {
            Ok(Answer::NotFound)
        }
        _ => Err(no_page(status, judgement, at, by_proxy, true)),
    }
}

/// The failure of a reply with `status` that is no page to the step: a
/// success status with nothing in it, or a status that is no success.
/// `by_proxy`: a 502 or 504 the proxy wrote, not the origin; `asked`: the
/// reply is to the address the request asked for, not to one the page
/// went to by itself.
fn no_page(
    status: u16,
    judgement: Option<&Judgement>,
    at: Attempt,
    by_proxy: bool,
    asked: bool,
) -> Failure {
    let http = |reason: FailureReason| Failure::new(reason, format!("http status {status}"));
    match status {
        407 => Failure::new(
            FailureReason::ProxyUnavailable,
            "proxy authentication required",
        ),
        200..=299 => Failure::new(
            FailureReason::EmptyBody,
            format!("empty body (status {status})"),
        ),
        403 => http(refusal(Refusal::Denied, at)),
        429 => {
            let mut failure = http(FailureReason::RateLimited);
            failure.retry_after_ms = judgement.and_then(|j| j.retry_after_ms);
            failure
        }
        // The way to the site broke.
        502 | 504 if by_proxy => http(FailureReason::Connect),
        // The address asked for does not exist or cannot be: the request's.
        // One the page went to by itself is the site's own doing, as any
        // other status of it.
        404 | 410 | 414 if asked => http(FailureReason::NoSuchPage),
        // Any other refusal of the request (a `408` among them: the site
        // gave up waiting on it) is the site's answer to us, and so is a
        // server error and a redirect we did not (or could not) follow.
        300..=599 => http(FailureReason::HttpStatus),
        // A status no HTTP class names (LinkedIn's `999`) says nothing by
        // itself: what the judge made of the reply decides, as for a page
        // with a success status (a page withheld is the visitor refused),
        // and with no rule naming it, it is the site's answer to us all the
        // same, never our engine's fault.
        600..=999 => judgement
            .and_then(|j| unwhole(j, status, at))
            .unwrap_or_else(|| http(FailureReason::HttpStatus)),
        _ => Failure::new(FailureReason::Engine, format!("unexpected status {status}")),
    }
}

/// A document a live page went to, its first as any other, that the site
/// answered with a status and nothing its tool shows (an error status with
/// no body, say): its tool's own error page committed in its place, so no
/// page of it was judged ([`went_to`]).
#[derive(Debug, Clone)]
pub struct WentTo {
    /// The status the site answered the document with.
    pub status: u16,
    /// The reply carries a header only a proxy writes (the seed's
    /// `proxy-error-headers`, [`crate::judge::Judge::proxy_wrote`]).
    pub proxy_wrote: bool,
    /// The document is the one the step asked for, the page's first; not
    /// one the page went to by itself.
    pub asked: bool,
    /// What the page was judged last before it went there (none: whole,
    /// or never judged).
    pub before: Option<Before>,
}

/// A page's judgement, with the status of the reply it was judged by.
#[derive(Debug, Clone)]
pub struct Before {
    /// The status of the reply the page was judged by.
    pub status: u16,
    /// What the page was judged.
    pub judgement: Judgement,
}

/// What a document the page navigated to without a page ([`WentTo`]) means
/// for the step at `at`. If a judgement had already failed the page (check,
/// block, address denied, rate limit), that judgement stands with its vendor
/// and check. Otherwise it is a bodiless reply with its status, as
/// [`no_page`] reads one: to the address the step asked for (a missing
/// address the request's), or to one the page chose (a missing address the
/// site's doing). Proxy-written replies (its 407, or 502/504 for unreachable
/// sites) are never the site's.
pub fn went_to(went: &WentTo, at: Attempt) -> Failure {
    let status = went.status;
    let by_proxy = matches!(status, 502 | 504) && at.used_proxy && went.proxy_wrote;
    if status == 407 || by_proxy {
        return no_page(status, None, at, by_proxy, went.asked);
    }
    let refused = went.before.as_ref().and_then(|before| {
        let mut failure = judged_failure(&before.judgement, before.status, at)?;
        failure.message = format!("what the page showed before it: {}", failure.message);
        Some(carrying(failure, &before.judgement))
    });
    refused.unwrap_or_else(|| no_page(status, None, at, false, went.asked))
}

/// A gateway error written by the proxy rather than the origin: the reply
/// carries a header only a proxy writes (the seed's `proxy-error-headers`).
pub(crate) fn is_proxy_generated(lists: &Lists, headers: &HeaderMap) -> bool {
    headers
        .keys()
        .any(|name| lists.proxy_error_headers.is_match(name.as_str()))
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/outcome/reply.rs"]
mod tests;
