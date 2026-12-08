use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Registration, RegistryStore, Said};
use crate::stores::BusError;

/// How long a registration lives unless its instance beats again.
pub(super) const LIFE: Duration = Duration::from_secs(15);
/// How often an instance says it is alive.
const BEAT: Duration = Duration::from_secs(2);

/// Told when what an instance registers may have changed.
#[derive(Debug, Clone, Default)]
pub struct Changes(Arc<Notify>);

impl Changes {
    /// Give notice that what the instance registers may have changed.
    pub fn changed(&self) {
        self.0.notify_one();
    }

    /// Wait for the next notice (or one given since the last was heard).
    pub async fn heard(&self) {
        self.0.notified().await;
    }
}

/// Whether an instance is there to serve, asked by its heartbeat at each beat and at each change
/// it hears ([`spawn_heartbeat`]).
#[async_trait]
pub trait Presence: Send + Sync + 'static {
    /// It is there to serve now. The heartbeat sets it no bound: what it asks is bounded by its
    /// own, and nothing beats meanwhile.
    async fn present(&self) -> bool;
}

/// An instance that depends on nothing apart from itself: always there.
#[derive(Debug, Clone, Copy, Default)]
pub struct Always;

#[async_trait]
impl Presence for Always {
    async fn present(&self) -> bool {
        true
    }
}

/// Advertise this instance while `presence` says it is there, until `shutdown`, then withdraw it.
///
/// `presence` is asked at each beat and at each change heard. Not there, the registration is
/// withdrawn once and nothing beats; there again, it is registered in full.
pub fn spawn_heartbeat<F>(
    store: Arc<dyn RegistryStore>,
    current: F,
    presence: impl Presence,
    changes: Changes,
    shutdown: CancellationToken,
) where
    F: Fn() -> Registration + Send + 'static,
{
    tokio::spawn(async move {
        let key = current().key();
        // The registration the directories were last told in full.
        let mut told: Option<Registration> = None;
        let mut next_beat = Instant::now();
        loop {
            let heard = tokio::select! {
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep_until(next_beat) => false,
                () = changes.heard() => true,
            };
            let present = tokio::select! {
                biased;
                () = shutdown.cancelled() => break,
                present = presence.present() => present,
            };
            if !present {
                if told.take().is_some()
                    && let Err(err) = store.withdraw(&key).await
                {
                    // Not withdrawn, it expires.
                    failed("registry withdrawal failed", &err);
                }
                next_beat = Instant::now() + BEAT;
                continue;
            }
            let now = current();
            if heard && told.as_ref().is_some_and(|t| t.routes_as(&now)) {
                continue;
            }
            let said = match &told {
                Some(t) if t.routes_as(&now) => Said::Beat {
                    key: key.clone(),
                    status: now.status().cloned(),
                },
                _ => Said::Up {
                    registration: now.clone(),
                },
            };
            match store.beat(&now, LIFE, &said).await {
                Ok(()) => {
                    if matches!(said, Said::Up { .. }) {
                        told = Some(now);
                    }
                }
                // Said in full on the next one.
                Err(err) => {
                    failed("registry heartbeat failed", &err);
                    told = None;
                }
            }
            next_beat = Instant::now() + BEAT;
        }
        // Not withdrawn, it expires.
        let _ = store.withdraw(&key).await;
    });
}

/// What the registry's store did not do, logged: a warning when it was not reached, else an error.
fn failed(what: &str, err: &BusError) {
    if err.is_unreached() {
        tracing::warn!(error = %crate::error::chain(err), "{what}");
    } else {
        tracing::error!(error = %crate::error::chain(err), "{what}");
    }
}

#[cfg(test)]
#[path = "../../tests/unit/registry/heartbeat.rs"]
mod tests;
