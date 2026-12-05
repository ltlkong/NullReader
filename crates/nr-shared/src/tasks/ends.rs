//! What follows a step's end: one table of failure reasons, one row each ([`row`]).

use crate::model::{Failure, FailureReason, Refusal, StepRecord, TaskEnd};

/// What the task leaves out after a reason.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeavesOut {
    /// Nothing is left out.
    Nothing,
    /// Its kind, in every state and through every exit, whatever its class.
    Kind,
    /// The warm state of its kind through its exit, which is gone.
    WarmRoute,
}

/// What a reason marks on the step's exit ([`crate::proxy_pool::StepMark`], left by the step's
/// report), beside a refusal of its address ([`Row::refused`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    /// Slowed on the site.
    Slowed,
    /// Down everywhere.
    Down,
    /// Its group left out on the site.
    LeftOut,
}

/// What the learned rows count of a step that failed for a reason ([`crate::learning`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Learns {
    /// Nothing at all, not even its exit's time to its document: the site said nothing of the
    /// visitor.
    Nothing,
    /// Its exit's time to its document alone: nothing of the visitor.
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
    /// When the site's errors are its own reply ([`own_answer`]).
    OwnAnswer,
}

/// A row of the table: everything that follows a reason.
#[derive(Debug, Clone)]
pub struct Row {
    /// The task's next route goes through another exit first, its kind as likely as before.
    pub changes_exit: bool,
    /// The step ended for its address, so another route replaces it at once while the task's others
    /// run.
    pub at_its_address: bool,
    /// What the task leaves out from then on.
    pub leaves_out: LeavesOut,
    /// What the site did with the visitor, when it refused it.
    pub refused: Option<Refusal>,
    /// What is marked on the step's exit, if anything (a refusal of its address marks it refused on
    /// the site: [`Row::refused`]).
    pub marks: Option<Mark>,
    /// The session the step carried dies.
    pub kills_session: bool,
    /// What the learned rows count.
    pub learns: Learns,
    /// Whether the task ends.
    pub ends: Ends,
    /// The HTTP status of a task that fails so.
    pub status: u16,
}

/// The row of `failure`'s reason.
pub fn of(failure: &Failure) -> Row {
    row(failure.reason)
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
        changes_exit: false,
        at_its_address: false,
        leaves_out: LeavesOut::Nothing,
        refused: None,
        marks: None,
        kills_session: false,
        learns: Learns::Document,
        ends: Ends::Never,
        status: 500,
    };
    // A refusal of the visitor also spoils the session it carried.
    let refused = Row {
        at_its_address: true,
        refused: Some(Refusal::Visitor),
        kills_session: true,
        learns: Learns::TurnedAway,
        status: 502,
        ..base.clone()
    };
    // The site's error for this visit.
    let site_error = Row {
        changes_exit: true,
        at_its_address: true,
        ends: Ends::OwnAnswer,
        status: 502,
        ..base.clone()
    };
    // No answer through the exit, or a fault on the way: the next route goes through another exit.
    let no_answer = Row {
        changes_exit: true,
        ..base.clone()
    };
    // The request's own end: nothing else is tried.
    let users = Row {
        ends: Ends::Task(TaskEnd::Request),
        status: 422,
        ..base.clone()
    };
    // The exit's proxy failed: another route in its place at once, the exit marked.
    let proxy = |mark| Row {
        at_its_address: true,
        marks: Some(mark),
        status: 502,
        ..base.clone()
    };
    match reason {
        R::Blocked | R::Captcha => refused,
        // The address refused, not the visitor: the same kind through another exit.
        R::ExitRefused => Row {
            changes_exit: true,
            refused: Some(Refusal::Address),
            ..refused
        },
        R::RateLimited => Row {
            at_its_address: true,
            marks: Some(Mark::Slowed),
            learns: Learns::TurnedAway,
            status: 502,
            ..base.clone()
        },
        R::SessionExpired => Row {
            at_its_address: true,
            kills_session: true,
            learns: Learns::TurnedAway,
            status: 502,
            ..base.clone()
        },
        R::SessionUnusable => Row {
            at_its_address: true,
            kills_session: true,
            learns: Learns::Nothing,
            status: 502,
            ..base.clone()
        },
        R::NotWhole => Row {
            leaves_out: LeavesOut::Kind,
            learns: Learns::NotWhole,
            status: 502,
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
            status: 502,
            ..no_answer
        },
        R::Connect | R::Tls | R::SiteActionMisfit | R::PageMoved | R::Unsolved => Row {
            status: 502,
            ..no_answer
        },
        R::ProxyUnavailable => proxy(Mark::Down),
        R::ProxyConnect => proxy(Mark::LeftOut),
        R::Timeout => Row {
            learns: Learns::Stopped,
            status: 504,
            ..no_answer
        },
        R::NotTaken => Row {
            learns: Learns::Nothing,
            status: 504,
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
        // Never a task's end: a broken invariant.
        R::Canceled => Row {
            learns: Learns::Stopped,
            ..base.clone()
        },
        R::Storage | R::Unavailable => Row {
            status: 503,
            ..no_answer
        },
        R::Parser | R::Engine | R::Internal => no_answer,
        R::Lost => Row {
            ends: Ends::After(LOST_TWICE),
            ..base.clone()
        },
    }
}

/// How many exits in all must have given the same server error before it is the site's own reply.
const SAME_SERVER_ERROR_EXITS: usize = 3;

/// Why a task's site errors count as the site's own reply, after which nothing else is tried.
pub fn own_answer(replies: &[(u16, Option<&str>)], serving_exits: usize) -> Option<String> {
    let (status, _) = *replies.last()?;
    if !(500..=599).contains(&status) {
        return None;
    }
    let mut exits: Vec<Option<&str>> = replies
        .iter()
        .filter(|(s, _)| *s == status)
        .map(|(_, exit)| *exit)
        .collect();
    exits.sort_unstable();
    exits.dedup();
    if serving_exits <= 1 {
        return Some(format!(
            "the site's own reply: status {status}, and only one exit serves the site"
        ));
    }
    (exits.len() >= SAME_SERVER_ERROR_EXITS.min(serving_exits)).then(|| {
        format!(
            "the site's own reply: status {status} through {} exits",
            exits.len()
        )
    })
}

#[cfg(test)]
#[path = "../../tests/unit/tasks/ends.rs"]
mod tests;
