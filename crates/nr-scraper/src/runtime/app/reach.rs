//! A scraper serves only while its engine's tool is reached (owner, 2026-12-07): the registry's
//! heartbeat asks ([`Reached`]), and no step is picked while it is not ([`pick_while_reached`]).

use std::future::Future;
use std::sync::Arc;

use async_trait::async_trait;
use nr_shared::error::chain;
use nr_shared::registry::Presence;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::engine::ScrapeEngine;

/// Whether the engine's tool was reached when last asked: none before it was first asked.
pub(super) type Reach = watch::Receiver<Option<bool>>;

/// The scraper's presence, which the registry's heartbeat asks at each beat and each change it
/// hears: its engine's tool reached ([`ScrapeEngine::reach`]). The answer is kept for its picking.
pub(super) struct Reached {
    engine: Arc<dyn ScrapeEngine>,
    told: watch::Sender<Option<bool>>,
}

impl Reached {
    /// The presence of `engine`'s tool, and where its picking reads the answer.
    pub(super) fn new(engine: Arc<dyn ScrapeEngine>) -> (Self, Reach) {
        let (told, reach) = watch::channel(None);
        (Self { engine, told }, reach)
    }
}

#[async_trait]
impl Presence for Reached {
    /// Logged only when the answer changes, the first one included.
    async fn present(&self) -> bool {
        let reached = self.engine.reach().await;
        let now = reached.is_ok();
        if self.told.send_replace(Some(now)) != Some(now) {
            match reached {
                Ok(()) => {
                    tracing::info!(
                        "its tool is reached: the scraper is registered and takes steps"
                    );
                }
                Err(err) => tracing::warn!(
                    error = %chain(&err),
                    "its tool cannot be reached: the scraper is not registered and takes no steps until it is"
                ),
            }
        }
        now
    }
}

/// Pick by `pick` each time the tool is reached, until `shutdown`. The token `pick` is given is
/// cancelled once the tool is no longer reached: `pick` stops claiming, and returns once the steps
/// it runs ended as they do.
pub(super) async fn pick_while_reached<F, Fut>(
    mut reach: Reach,
    shutdown: CancellationToken,
    mut pick: F,
) where
    F: FnMut(CancellationToken) -> Fut,
    Fut: Future<Output = ()>,
{
    loop {
        // Shutdown first: the tool reached then begins no picking.
        let reached = tokio::select! {
            biased;
            () = shutdown.cancelled() => false,
            told = until_reached(&mut reach) => told,
        };
        if !reached {
            return;
        }
        let picking = shutdown.child_token();
        let picked = pick(picking.clone());
        tokio::pin!(picked);
        let gone = tokio::select! {
            // Ended by shutdown.
            () = &mut picked => false,
            _ = until_gone(&mut reach) => true,
        };
        if gone {
            picking.cancel();
            picked.await;
        }
    }
}

/// Once the tool is reached; false when it will be told no more.
async fn until_reached(reach: &mut Reach) -> bool {
    reach.wait_for(|told| *told == Some(true)).await.is_ok()
}

/// Once the tool is no longer reached; false when it will be told no more.
async fn until_gone(reach: &mut Reach) -> bool {
    reach.wait_for(|told| *told != Some(true)).await.is_ok()
}

#[cfg(test)]
#[path = "../../../tests/unit/runtime/app/reach.rs"]
mod tests;
