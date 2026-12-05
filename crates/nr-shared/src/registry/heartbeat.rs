use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{Registration, RegistryStore, Said};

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

/// Advertise this instance until `shutdown`, then withdraw it.
pub fn spawn_heartbeat<F>(
    store: Arc<dyn RegistryStore>,
    current: F,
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
            tokio::select! {
                () = shutdown.cancelled() => break,
                () = tokio::time::sleep_until(next_beat) => {}
                () = changes.heard() => {
                    let now = current();
                    if told.as_ref().is_some_and(|t| t.routes_as(&now)) {
                        continue;
                    }
                }
            }
            let now = current();
            let said = match &told {
                Some(t) if t.routes_as(&now) => Said::Beat {
                    key: key.clone(),
                    status: now.status().cloned(),
                },
                _ => Said::Up {
                    registration: now.clone(),
                },
            };
            let beat = store.beat(&now, LIFE, &said).await;
            match beat {
                Ok(()) => {
                    if matches!(said, Said::Up { .. }) {
                        told = Some(now);
                    }
                }
                // Said in full on the next one.
                Err(err) => {
                    if err.is_unreached() {
                        tracing::warn!(error = %crate::error::chain(&err), "registry heartbeat failed");
                    } else {
                        tracing::error!(error = %crate::error::chain(&err), "registry heartbeat failed");
                    }
                    told = None;
                }
            }
            next_beat = Instant::now() + BEAT;
        }
        // Not withdrawn, it expires.
        let _ = store.withdraw(&key).await;
    });
}
