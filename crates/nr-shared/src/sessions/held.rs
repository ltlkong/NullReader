//! [`HeldSessions`]: the pool as every service uses it.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use moka::sync::Cache;
use tokio_util::sync::CancellationToken;

use super::model::{KnownLifetime, PooledSession, SiteSessions};
use super::pick::{self, Ask, Picked};
use super::store::{Change, SessionStore};
use crate::bus::BusError;
use crate::held::budget::SiteHoldings;
use crate::held::{self, Follow, Held, Weigh, weigh};
use crate::model::{ScraperKind, SessionRef};
use crate::time::Clock;

/// The session pool as every service uses it.
#[derive(Clone)]
pub struct HeldSessions {
    store: Arc<dyn SessionStore>,
    clock: Clock,
    /// What was read under each origin, kept by the changes heard.
    held: Arc<Held<String, Arc<SiteSessions>>>,
    /// How many requests each origin was picked for here: where the next one starts among its
    /// sessions.
    turns: Cache<String, Arc<AtomicU64>>,
}

impl std::fmt::Debug for HeldSessions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldSessions")
            .field("clock", &self.clock)
            .field("held", &self.held)
            .field("turns", &self.turns)
            .finish_non_exhaustive()
    }
}

impl HeldSessions {
    /// Holding what `held` gives the sessions and the turns; the time read by `clock`.
    pub fn new(store: Arc<dyn SessionStore>, clock: Clock, held: &SiteHoldings) -> Self {
        Self {
            store,
            clock,
            held: Arc::new(Held::new(held.sessions)),
            turns: weigh::cache(held.turns),
        }
    }

    /// Hold what is read, kept by the changes heard, until `shutdown` ([`held::follow`]).
    pub async fn follow(&self, shutdown: CancellationToken) {
        let store = self.store.clone();
        let token = shutdown.clone();
        held::follow(
            self.clone(),
            move |hear| store.follow(token, hear),
            shutdown,
        )
        .await;
    }

    /// What the pool holds for `origin`, to pick from for one request ([`SiteView::pick`]).
    ///
    /// # Errors
    /// [`BusError`] when what is not held cannot be read from the store, or does not decode.
    pub async fn site(&self, origin: &str) -> Result<SiteView, BusError> {
        let held = self.read(origin).await?;
        Ok(SiteView {
            held,
            turn: self
                .turns
                .get_with_by_ref(origin, || Arc::new(AtomicU64::new(0))),
        })
    }

    /// Every session the pool holds for `origin` that has not ended.
    ///
    /// # Errors
    /// [`BusError`] when what is not held cannot be read from the store, or does not decode.
    pub async fn of(&self, origin: &str) -> Result<Vec<Arc<PooledSession>>, BusError> {
        let now = self.clock.now_ms();
        let held = self.read(origin).await?;
        Ok(held
            .sessions
            .iter()
            .filter(|s| s.ends_at_ms() > now)
            .cloned()
            .collect())
    }

    /// `session`, captured through its exit, joins the pool under `origin`, in one write.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn add(
        &self,
        origin: &str,
        session: &PooledSession,
        replaces: Option<&str>,
    ) -> Result<(), BusError> {
        self.store.add(origin, session, replaces).await
    }

    /// The session no longer works (a site refused it): it leaves the pool.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn discard(&self, origin: &str, storage_key: &str) -> Result<(), BusError> {
        self.store.discard(origin, storage_key).await
    }

    /// A user step got a whole page with the session.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn prove(&self, origin: &str, storage_key: &str) -> Result<(), BusError> {
        self.store.prove(origin, storage_key).await
    }

    /// The seed was deleted, or redefined to another address.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn exit_gone(&self, seed_id: &str) -> Result<usize, BusError> {
        self.store.exit_gone(seed_id).await
    }

    /// How long the sessions of `origin` live for the tasks of `country` was measured.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn set_lifetime(
        &self,
        origin: &str,
        country: &str,
        lifetime: Option<KnownLifetime>,
    ) -> Result<(), BusError> {
        self.store
            .set_lifetime(origin, &country.to_ascii_uppercase(), lifetime)
            .await
    }

    /// The origin's sessions and their measured lifetimes.
    async fn read(&self, origin: &str) -> Result<Arc<SiteSessions>, BusError> {
        let origin = origin.to_string();
        self.held
            .get_or_read(&origin, async {
                Ok::<_, BusError>(Arc::new(self.store.read(&origin).await?))
            })
            .await
    }
}

/// What the pool holds, kept by the changes the store's writes publish.
impl Follow for HeldSessions {
    type Change = Change;

    async fn read(&self) -> Result<(), BusError> {
        self.held.read_afresh();
        Ok(())
    }

    fn apply(&self, change: Change) {
        let held = &self.held;
        match change {
            Change::Added { origin, session } => {
                let now = self.clock.now_ms();
                held.change(&origin, |site| Arc::make_mut(site).put(*session, now));
            }
            Change::Proven {
                origin,
                storage_key,
            } => held.change(&origin, |site| Arc::make_mut(site).prove(&storage_key)),
            Change::Removed {
                origin,
                storage_key,
            } => held.change(&origin, |site| {
                Arc::make_mut(site).remove(&storage_key);
            }),
            Change::Lifetime {
                origin,
                country,
                lifetime,
            } => {
                held.change(&origin, |site| {
                    Arc::make_mut(site).set_lifetime(&country, lifetime);
                });
            }
        }
    }
}

/// What an origin's sessions weigh as held.
impl Weigh for SiteSessions {
    fn heap(&self) -> usize {
        self.sessions.heap() + self.lifetimes.heap()
    }
}

/// A lifetime owns nothing.
impl Weigh for KnownLifetime {
    fn heap(&self) -> usize {
        0
    }
}

impl Weigh for PooledSession {
    fn heap(&self) -> usize {
        self.session.heap() + self.exit.heap()
    }
}

impl Weigh for SessionRef {
    fn heap(&self) -> usize {
        self.storage_key.heap() + self.scraper.heap()
    }
}

/// A kind as read owns its name.
impl Weigh for ScraperKind {
    fn heap(&self) -> usize {
        self.as_str().len() + weigh::ALLOCATION
    }
}

/// What the pool holds for a site, as read for one request.
#[derive(Debug)]
pub struct SiteView {
    held: Arc<SiteSessions>,
    /// How many requests the site was picked for in this process.
    turn: Arc<AtomicU64>,
}

impl SiteView {
    /// The sessions lent to the request `ask` now, in the order to try them, and those left out
    /// because their exits cannot be used now (`pick`).
    pub fn pick(self, ask: &Ask<'_>) -> Picked {
        let lifetime = self.held.lifetime_ms(ask.country, ask.now_ms);
        let picked = pick::standing(self.held.sessions.clone(), lifetime, ask);
        if picked.usable().len() < 2 {
            return picked;
        }
        picked.turned(self.turn.fetch_add(1, Ordering::Relaxed))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/sessions/held.rs"]
mod tests;
