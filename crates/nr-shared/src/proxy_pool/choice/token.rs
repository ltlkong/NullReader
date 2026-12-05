//! Rotating-seed session tokens.

use crate::model::StepId;
use uuid::Uuid;

/// Token for a fresh exit: unique per (task, step), alphanumeric, deterministic so a replayed plan
/// is the same.
pub fn token(task_id: Uuid, step: StepId) -> String {
    let hex = task_id.simple().to_string();
    format!("{}{step:x}", &hex[hex.len() - 16..])
}

#[cfg(test)]
#[path = "../../../tests/unit/proxy_pool/choice/token.rs"]
mod tests;
