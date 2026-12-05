//! What a program's steps may be, checked when the seed is taken.

use nr_shared::model::Action;

/// A program's steps: at least one, each well formed ([`Action::check`]), no `wait` and no
/// `capture`.
pub(super) fn seeded(steps: &[Action]) -> Result<(), String> {
    if steps.is_empty() {
        return Err("at least one step is written".into());
    }
    for (i, step) in steps.iter().enumerate() {
        if matches!(step, Action::Wait { .. }) {
            return Err(format!(
                "step {i}: a seeded step does not wait a fixed time (wait_for an element instead)"
            ));
        }
        if matches!(step, Action::Capture { .. }) {
            return Err(format!(
                "step {i}: a seeded step takes no snapshot (only a request's selectors read one)"
            ));
        }
        step.check().map_err(|why| format!("step {i}: {why}"))?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/actions/check/mod.rs"]
mod tests;
