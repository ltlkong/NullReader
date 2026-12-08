//! What follows a step's end: one table of failure reasons, one row each ([`row`]), whether the
//! session it carried dies ([`session_dies`]), whether the site token it went out with is dropped
//! ([`site_token_drop`]), and the HTTP status of a task that fails, by its row's blame and its end
//! ([`status`]).

use crate::model::{
    Blame, CheckId, Failure, FailureReason, GroupKey, Refusal, StepRecord, TaskEnd, WaitedOn,
};
use crate::proxy_pool::{ExitAddress, TokenDrop};

/// What the task leaves out after a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeavesOut {
    /// Nothing is left out.
    Nothing,
    /// Its kind, in every state and through every exit, whatever its class.
    Kind,
    /// The warm state of its kind through its exit, which is gone.
    WarmRoute,
    /// The cached route, whose stored page is gone.
    CachedRoute,
}

/// What a step's end marks on its exit ([`crate::proxy_pool::StepMark`], left by the step's report;
/// [`exit_mark`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Slowed on the site. Never on a rotating seed, whose site token is dropped instead
    /// ([`Row::drops_site_token`]).
    Slowed,
    /// Down everywhere.
    Down,
    /// Its group left out on the site.
    LeftOut,
    /// Refused on the site, by its address: the site denied the address through it (the judge's
    /// address denied, `exit_refused`). Never on a rotating seed, whose site token is dropped
    /// instead ([`Row::drops_site_token`]). A visitor the site refused is its kind's and marks
    /// nothing (owner, 2026-12-08).
    Refused,
    /// Held up, on every site (2026-12-07: logic fix: some seeds' proxies hung up to 10 s on
    /// `CONNECT`, on most sites, and no step's end said so; the round 2 plan said on the site). On
    /// a row, only when the step waited on its exit (`WaitedOn::Exit`): its time ran out while its
    /// proxy had not opened the way to the site, or the proxy gave the tunnel up with its own
    /// server error. And a step that went late standing at its exit (`StepRecord::late`) marks it
    /// so, unless its row marks another ([`exit_mark`]).
    HeldUp,
}

/// What the learned rows count of a step that failed for a reason ([`crate::learning`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Learns {
    /// Nothing at all, not even its kind's time to its document: the site said nothing of the
    /// visitor.
    Nothing,
    /// Its kind's time to its document alone (owner, 2026-12-08: no exit's time is learned):
    /// nothing of the visitor.
    Document,
    /// The site turned the step away.
    TurnedAway,
    /// Passed and collected, never whole: the page came not whole.
    NotWhole,
    /// Stopped before it collected its page.
    Stopped,
}

/// How many of a task's steps that ended for one reason end the task, and why it ends, in words, by
/// the count reached.
#[derive(Debug, Clone)]
pub struct Limit {
    /// The count of such steps that ends the task.
    pub most: usize,
    /// Why the task ends.
    pub ended: TaskEnd,
    /// Why the task ends, in words, by the count reached.
    pub says: fn(usize) -> String,
}

/// Whether a reason ends the task.
#[derive(Debug, Clone)]
pub enum Ends {
    /// It does not: the task goes on with its next routes.
    Never,
    /// At once, so: nothing else is tried.
    Task(TaskEnd),
    /// Once this many of its steps ended so.
    After(Limit),
    /// When the site's errors are its own reply: the same status through enough exit groups
    /// ([`own_answer`]).
    OwnAnswer,
}

/// A row of the table: everything that follows a reason.
#[derive(Debug, Clone)]
pub struct Row {
    /// Whom a failure for the reason is held against ([`FailureReason::blame`], the API's
    /// `blame`).
    pub blame: Blame,
    /// The task's next route goes through another exit first, its kind as likely as before.
    pub changes_exit: bool,
    /// The step ended for its address, so another route replaces it at once while the task's others
    /// run.
    pub at_its_address: bool,
    /// What the task leaves out from then on.
    pub leaves_out: LeavesOut,
    /// What the site did with the visitor, when it refused it.
    pub refused: Option<Refusal>,
    /// What is marked on the step's exit, if anything ([`exit_mark`]).
    pub marks: Option<Mark>,
    /// The session the step carried dies.
    pub kills_session: bool,
    /// The site token of the rotating seed the step went out through is dropped: the end changes
    /// the address the seed shows the site (routes.md, **A site's token on a rotating seed**).
    pub drops_site_token: bool,
    /// What the learned rows count.
    pub learns: Learns,
    /// Whether the task ends.
    pub ends: Ends,
}

/// What the end of a step that failed with `failure` marks on its exit, by where it stood when it
/// went late (`late`; none: it never did):
///
/// - its row's mark, held up only when it waited on its exit ([`Mark::HeldUp`]);
/// - else the exit held up when the step went late standing at it (`WaitedOn::Exit`): a step
///   cancelled there before it went late marks nothing.
///
/// A step that won marks none of these.
pub fn exit_mark(failure: &Failure, late: Option<&WaitedOn>) -> Option<Mark> {
    let row = of(failure);
    let exit = Some(&WaitedOn::Exit);
    match row.marks {
        Some(Mark::HeldUp) if failure.waited_on.as_deref() == exit => Some(Mark::HeldUp),
        Some(Mark::HeldUp) | None => (late == exit).then_some(Mark::HeldUp),
        Some(mark) => Some(mark),
    }
}

/// The row of `failure`'s reason.
pub fn of(failure: &Failure) -> Row {
    row(failure.reason)
}

/// Whether the session a step carried dies with the step's end, which failed with `failure` (none:
/// it won), its page having met `passed_check` before it opened ([`StepRecord::passed_check`]):
/// when the failure's row kills it ([`Row::kills_session`]), or when its page met a check first,
/// whatever the step ended with (owner, 2026-12-08): the session was earned past the site's
/// checks, so one that meets a check again was refused at its age, though the step got past it.
///
/// Every reader of a session's end reads it here: the session pool, which drops the session in the
/// write that records the step's end; the planner, which lends it to none of the task's next
/// routes; the scraper's loaded bundles; the earning service.
pub fn session_dies(failure: Option<&Failure>, passed_check: Option<&CheckId>) -> bool {
    failure.is_some_and(|failure| of(failure).kills_session) || passed_check.is_some()
}

/// The site's token to drop after step `o`'s end: the one it went out with
/// ([`StepRecord::site_token`]) through a rotating seed, when its failure's row drops it
/// ([`Row::drops_site_token`]). Only that token leaves the site's tokens: the site's others stay.
///
/// Every writer of a step's end reads it here: task management, in the write that records a user
/// step's end beyond its task and in a background step's report.
pub fn site_token_drop(o: &StepRecord) -> Option<TokenDrop> {
    let (seed, token) = (o.proxy_id.as_ref()?, o.site_token.as_ref()?);
    o.failure
        .as_ref()
        .is_some_and(|f| of(f).drops_site_token)
        .then(|| TokenDrop {
            origin: o.site.origin.clone(),
            address: ExitAddress::through(seed, token),
        })
}

/// The HTTP status of a task that failed: one rule over its cause's row's blame and its end
/// ([`TaskEnd::status`], which the clients read too).
pub fn status(ended: &TaskEnd, cause: &Failure) -> u16 {
    ended.status(of(cause).blame)
}

/// Whether `o` failed with its page not whole: its reason's row counts it so, whatever its writer
/// saw.
pub fn not_whole(o: &StepRecord) -> bool {
    o.failure
        .as_ref()
        .is_some_and(|f| of(f).learns == Learns::NotWhole)
}

/// A step that took its scraper down would take it down again, and with it every other step that
/// scraper holds.
const LOST_TWICE: Limit = Limit {
    most: 2,
    ended: TaskEnd::Lost,
    says: |lost| {
        format!("the task lost its scraper {lost} times: it may be what takes a scraper down")
    },
};

/// The row of `reason`.
pub fn row(reason: FailureReason) -> Row {
    use FailureReason as R;
    let base = Row {
        blame: reason.blame(),
        changes_exit: false,
        at_its_address: false,
        leaves_out: LeavesOut::Nothing,
        refused: None,
        marks: None,
        kills_session: false,
        drops_site_token: false,
        learns: Learns::Document,
        ends: Ends::Never,
    };
    // A refusal of the visitor also spoils the session it carried. It is its kind's: it marks
    // nothing on the exit it went out through (owner, 2026-12-08). A rotating seed shows the site
    // another address next.
    let refused = Row {
        at_its_address: true,
        refused: Some(Refusal::Visitor),
        kills_session: true,
        drops_site_token: true,
        learns: Learns::TurnedAway,
        ..base.clone()
    };
    // The site's error for this visit.
    let site_error = Row {
        changes_exit: true,
        at_its_address: true,
        ends: Ends::OwnAnswer,
        ..base.clone()
    };
    // No answer through the exit, or a fault on the way: the next route goes through another exit.
    let no_answer = Row {
        changes_exit: true,
        ..base.clone()
    };
    // No answer through the exit, its proxy holding the way to the site up when it waited on it.
    let held_up = Row {
        marks: Some(Mark::HeldUp),
        ..no_answer.clone()
    };
    // The request's own end: nothing else is tried.
    let users = Row {
        ends: Ends::Task(TaskEnd::Request),
        ..base.clone()
    };
    // The exit's proxy failed: another route in its place at once, the exit marked.
    let proxy = |mark| Row {
        at_its_address: true,
        marks: Some(mark),
        ..base.clone()
    };
    match reason {
        R::Blocked | R::Captcha => refused,
        // The address refused, not the visitor: the same kind through another exit, the exit marked
        // refused on the site.
        R::ExitRefused => Row {
            changes_exit: true,
            refused: Some(Refusal::Address),
            marks: Some(Mark::Refused),
            ..refused
        },
        R::RateLimited => Row {
            at_its_address: true,
            marks: Some(Mark::Slowed),
            drops_site_token: true,
            learns: Learns::TurnedAway,
            ..base.clone()
        },
        R::SessionExpired => Row {
            at_its_address: true,
            kills_session: true,
            learns: Learns::TurnedAway,
            ..base.clone()
        },
        R::SessionUnusable => Row {
            at_its_address: true,
            kills_session: true,
            learns: Learns::Nothing,
            ..base.clone()
        },
        R::NotWhole => Row {
            leaves_out: LeavesOut::Kind,
            learns: Learns::NotWhole,
            ..base.clone()
        },
        R::RenderFailed => Row {
            leaves_out: LeavesOut::Kind,
            learns: Learns::Nothing,
            ..base.clone()
        },
        R::HttpStatus | R::EmptyBody => site_error,
        R::NotAPage => Row {
            leaves_out: LeavesOut::Kind,
            learns: Learns::Nothing,
            ..base.clone()
        },
        R::NoSuchPage
        | R::NoSuchHost
        | R::ActionMisfit
        | R::BadAddress
        | R::NotMade
        | R::Disallowed => users,
        R::ExitDns => Row {
            at_its_address: true,
            ..no_answer
        },
        R::ProxyUnavailable => proxy(Mark::Down),
        R::ProxyConnect => proxy(Mark::LeftOut),
        R::Timeout => Row {
            learns: Learns::Stopped,
            ..held_up.clone()
        },
        R::NotTaken => Row {
            learns: Learns::Nothing,
            ..base.clone()
        },
        R::UsageLimit => Row {
            ends: Ends::Task(TaskEnd::Traffic),
            ..base.clone()
        },
        R::TooLarge => Row {
            ends: Ends::Task(TaskEnd::TooLarge),
            ..base.clone()
        },
        R::NoParkedPage => Row {
            at_its_address: true,
            leaves_out: LeavesOut::WarmRoute,
            learns: Learns::Nothing,
            ..base.clone()
        },
        R::NoStoredPage => Row {
            at_its_address: true,
            leaves_out: LeavesOut::CachedRoute,
            learns: Learns::Nothing,
            ..base.clone()
        },
        // Never a task's end: a broken invariant.
        R::Canceled => Row {
            learns: Learns::Stopped,
            ..base.clone()
        },
        // The site not reached through the exit: a route starts in its place at once (owner,
        // 2026-12-08).
        R::Connect => Row {
            at_its_address: true,
            ..held_up
        },
        R::Tls
        | R::SiteActionMisfit
        | R::PageMoved
        | R::Unsolved
        | R::Storage
        | R::Unavailable
        | R::Parser
        | R::Engine
        | R::Internal => no_answer,
        R::Lost => Row {
            ends: Ends::After(LOST_TWICE),
            ..base.clone()
        },
    }
}

/// How many exit groups in all must have given the same status before it is the site's own reply.
/// Groups, not exits (2026-12-08: logic fix): the seeds of one group are no independent witnesses
/// of the site. news.ycombinator.com answered `503` through three ISP seeds of one provider and
/// group in turn, the addresses it rate-limits, and the task failed in 1.9 s with 28 s left and
/// other groups unused; the page had come whole through one of those seeds before.
const SAME_REPLY_GROUPS: usize = 3;

/// Why a task's site errors count as the site's own reply, after which nothing else is tried: the
/// same status through [`SAME_REPLY_GROUPS`] exit groups, or through every one of the
/// `serving_groups` that serve the site when they are fewer, whatever the status (2026-12-08:
/// logic fix: a server error alone was; github.com answers `406` to `/sitemap.xml` through every
/// exit, and a map's sitemap file went through 26 exits in 4 countries until its deadline, 30 s,
/// holding the map). Each reply names its status and the group it came through
/// ([`GroupKey::of`]: a seed of no group is a group of its own; none: out directly).
pub fn own_answer(replies: &[(u16, Option<&GroupKey>)], serving_groups: usize) -> Option<String> {
    let (status, _) = *replies.last()?;
    let mut groups: Vec<Option<&GroupKey>> = replies
        .iter()
        .filter(|(s, _)| *s == status)
        .map(|(_, group)| *group)
        .collect();
    groups.sort_unstable();
    groups.dedup();
    if serving_groups <= 1 {
        return Some(format!(
            "the site's own reply: status {status}, and only one exit group serves the site"
        ));
    }
    (groups.len() >= SAME_REPLY_GROUPS.min(serving_groups)).then(|| {
        format!(
            "the site's own reply: status {status} through {} exit groups",
            groups.len()
        )
    })
}

#[cfg(test)]
#[path = "../../tests/unit/tasks/ends.rs"]
mod tests;
