//! Waiting for the earliest of a holding's entries to expire, one way ([`until_or_told`]).

use tokio::sync::Notify;
use tokio::time::Instant;

/// Until `at` (tokio's time), the earliest expiry of what is held, or until `told` is notified that
/// what is held changed, whichever comes first.
pub async fn until_or_told(at: Option<Instant>, told: &Notify) {
    match at {
        Some(at) => {
            tokio::select! {
                () = tokio::time::sleep_until(at) => {}
                () = told.notified() => {}
            }
        }
        None => told.notified().await,
    }
}

#[cfg(test)]
#[path = "../../tests/unit/time/wait.rs"]
mod tests;
