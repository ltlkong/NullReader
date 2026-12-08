//! What a request's actions may be, checked before a task is made of them.

use std::collections::BTreeSet;

use nr_shared::model::{Action, TARGET_WAIT_MS};

/// A request carries at most this many actions, a loop and each of its actions counted once.
pub(crate) const MAX_ACTIONS: usize = 50;
/// One `wait` waits at most this long.
pub(crate) const MAX_WAIT_MS: u64 = 15_000;
/// A request's `wait`s wait at most this long in all, a loop's once a turn.
pub(crate) const MAX_WAITS_MS: u64 = 20_000;
/// At most this many snapshots per request, a capture in a loop taking one a turn.
pub(crate) const MAX_CAPTURES: usize = 10;

/// A request's actions: at most [`MAX_ACTIONS`] written, each well formed ([`Action::check`]), its
/// `wait`s within [`MAX_WAIT_MS`] each and [`MAX_WAITS_MS`] in all, all they wait for shorter than
/// the time a scrape is given, `deadline_ms`, and at most [`MAX_CAPTURES`] snapshots, each capture's
/// name written once; what a loop's actions wait counts once a turn, and so does a snapshot it
/// takes.
pub(crate) fn check(actions: &[Action], deadline_ms: u64) -> Result<(), String> {
    let written: usize = actions
        .iter()
        .map(|action| match action {
            Action::Loop { actions, .. } => 1 + actions.len(),
            _ => 1,
        })
        .sum();
    if written > MAX_ACTIONS {
        return Err(format!(
            "at most {MAX_ACTIONS} actions are allowed, a loop's each counted (got {written})"
        ));
    }
    let (mut waits, mut waited) = (0u64, 0u64);
    for (i, action) in actions.iter().enumerate() {
        action.check().map_err(|why| format!("action {i}: {why}"))?;
        let (turns, each) = match action {
            Action::Loop { times, actions } => (u64::from(*times), actions.as_slice()),
            _ => (1, std::slice::from_ref(action)),
        };
        for (j, one) in each.iter().enumerate() {
            match one {
                Action::Wait { ms } => {
                    if *ms > MAX_WAIT_MS {
                        let at = match action {
                            Action::Loop { .. } => format!("action {i}: action {j} of the loop"),
                            _ => format!("action {i}"),
                        };
                        return Err(format!(
                            "{at}: a wait is at most {MAX_WAIT_MS} ms (got {ms})"
                        ));
                    }
                    waits = waits.saturating_add(ms.saturating_mul(turns));
                    waited = waited.saturating_add(ms.saturating_mul(turns));
                }
                Action::WaitFor { timeout_ms, .. } => {
                    let each = timeout_ms.unwrap_or(TARGET_WAIT_MS);
                    waited = waited.saturating_add(each.saturating_mul(turns));
                }
                _ => {}
            }
        }
    }
    let written = Action::captures(actions);
    let snapshots: u64 = written
        .iter()
        .map(|capture| u64::from(capture.looped.unwrap_or(1)))
        .sum();
    if snapshots > MAX_CAPTURES as u64 {
        return Err(format!(
            "at most {MAX_CAPTURES} captures are allowed, one in a loop counted once a turn (got {snapshots})"
        ));
    }
    let (mut named, mut repeated) = (BTreeSet::new(), BTreeSet::new());
    for capture in &written {
        if !named.insert(capture.name) {
            repeated.insert(capture.name);
        }
    }
    if !repeated.is_empty() {
        let names: Vec<String> = repeated.iter().map(|name| format!("{name:?}")).collect();
        return Err(format!(
            "each capture's name is given once; given more than once: {}",
            names.join(", ")
        ));
    }
    if waits > MAX_WAITS_MS {
        return Err(format!(
            "the waits come to {waits} ms, a loop's once a turn; at most {MAX_WAITS_MS} ms in all"
        ));
    }
    if waited >= deadline_ms {
        return Err(format!(
            "actions wait {waited} ms, which does not fit the {deadline_ms} ms a scrape is given"
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/helpers/actions.rs"]
mod tests;
