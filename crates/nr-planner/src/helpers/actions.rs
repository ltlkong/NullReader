//! What a request's actions may be, checked before a task is made of them.

use std::collections::BTreeSet;

use nr_shared::model::{Action, TARGET_WAIT_MS};

/// A request carries at most this many actions.
pub(crate) const MAX_ACTIONS: usize = 50;
/// One `wait` waits at most this long.
pub(crate) const MAX_WAIT_MS: u64 = 15_000;
/// A request's `wait`s wait at most this long in all.
pub(crate) const MAX_WAITS_MS: u64 = 20_000;
/// At most this many snapshots per request.
pub(crate) const MAX_CAPTURES: usize = 10;

/// A request's actions: at most [`MAX_ACTIONS`], each well formed ([`Action::check`]), its `wait`s
/// within [`MAX_WAIT_MS`] each and [`MAX_WAITS_MS`] in all, all they wait for shorter than the time
/// a scrape is given, `deadline_ms`, and at most [`MAX_CAPTURES`] captures, each name once.
pub(crate) fn check(actions: &[Action], deadline_ms: u64) -> Result<(), String> {
    if actions.len() > MAX_ACTIONS {
        return Err(format!("at most {MAX_ACTIONS} actions are allowed"));
    }
    let (mut waits, mut waited) = (0u64, 0u64);
    let (mut captures, mut named, mut repeated) = (0usize, BTreeSet::new(), BTreeSet::new());
    for (i, action) in actions.iter().enumerate() {
        action.check().map_err(|why| format!("action {i}: {why}"))?;
        match action {
            Action::Wait { ms } => {
                if *ms > MAX_WAIT_MS {
                    return Err(format!(
                        "action {i}: a wait is at most {MAX_WAIT_MS} ms (got {ms})"
                    ));
                }
                waits = waits.saturating_add(*ms);
                waited = waited.saturating_add(*ms);
            }
            Action::WaitFor { timeout_ms, .. } => {
                waited = waited.saturating_add(timeout_ms.unwrap_or(TARGET_WAIT_MS));
            }
            Action::Capture { name } => {
                captures += 1;
                if !named.insert(name.as_str()) {
                    repeated.insert(name.as_str());
                }
            }
            _ => {}
        }
    }
    if captures > MAX_CAPTURES {
        return Err(format!(
            "at most {MAX_CAPTURES} captures are allowed (got {captures})"
        ));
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
            "the waits come to {waits} ms; at most {MAX_WAITS_MS} ms in all"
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
