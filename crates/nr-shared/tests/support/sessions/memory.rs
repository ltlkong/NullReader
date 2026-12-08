//! [`SessionStore`] in process memory, for tests.

use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::model::Country;
use nr_shared::sessions::{Change, KnownLifetime, PooledSession, SessionStore, SiteSessions};
use nr_shared::stores::{BusError, Hear, Heard};

/// The session store in process memory, for tests.
#[derive(Default)]
pub struct MemorySessionStore {
    state: Mutex<State>,
}

impl std::fmt::Debug for MemorySessionStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemorySessionStore").finish_non_exhaustive()
    }
}

#[derive(Default)]
struct State {
    sites: HashMap<String, SiteSessions>,
    followers: Vec<Hear<Change>>,
    reads: usize,
}

impl State {
    fn say(&mut self, change: Change) {
        for on in &mut self.followers {
            on(Heard::Change(change.clone()));
        }
    }

    fn remove(&mut self, origin: &str, storage_key: &str) -> bool {
        let removed = self
            .sites
            .get_mut(origin)
            .is_some_and(|site| site.remove(storage_key));
        if removed {
            self.say(Change::Removed {
                origin: origin.to_string(),
                storage_key: storage_key.to_string(),
            });
        }
        removed
    }
}

impl MemorySessionStore {
    /// How many times it was read.
    pub fn reads(&self) -> usize {
        self.lock().reads
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("state lock")
    }
}

#[async_trait]
impl SessionStore for MemorySessionStore {
    async fn read(&self, origin: &str) -> Result<SiteSessions, BusError> {
        let mut state = self.lock();
        state.reads += 1;
        Ok(state.sites.get(origin).cloned().unwrap_or_default())
    }

    async fn add(
        &self,
        origin: &str,
        session: &PooledSession,
        replaces: Option<&str>,
    ) -> Result<(), BusError> {
        let mut state = self.lock();
        if let Some(replaced) = replaces {
            state.remove(origin, replaced);
        }
        state
            .sites
            .entry(origin.to_string())
            .or_default()
            .put(session.clone(), 0);
        state.say(Change::Added {
            origin: origin.to_string(),
            session: Box::new(session.clone()),
        });
        Ok(())
    }

    async fn discard(&self, origin: &str, storage_key: &str) -> Result<(), BusError> {
        self.lock().remove(origin, storage_key);
        Ok(())
    }

    async fn prove(&self, origin: &str, storage_key: &str) -> Result<(), BusError> {
        let mut state = self.lock();
        let unproven = state.sites.get(origin).is_some_and(|held| {
            held.sessions
                .iter()
                .any(|s| s.storage_key() == storage_key && !s.session.proven)
        });
        if unproven {
            if let Some(held) = state.sites.get_mut(origin) {
                held.prove(storage_key);
            }
            state.say(Change::Proven {
                origin: origin.to_string(),
                storage_key: storage_key.to_string(),
            });
        }
        Ok(())
    }

    async fn exit_gone(&self, seed_id: &str) -> Result<usize, BusError> {
        let mut state = self.lock();
        let gone: Vec<(String, String)> = state
            .sites
            .iter()
            .flat_map(|(origin, held)| {
                held.sessions
                    .iter()
                    .filter(|s| s.exit.id == seed_id)
                    .map(move |s| (origin.clone(), s.storage_key().to_string()))
            })
            .collect();
        for (origin, storage_key) in &gone {
            state.remove(origin, storage_key);
        }
        Ok(gone.len())
    }

    async fn set_lifetime(
        &self,
        origin: &str,
        country: Country,
        lifetime: Option<KnownLifetime>,
    ) -> Result<(), BusError> {
        let mut state = self.lock();
        state
            .sites
            .entry(origin.to_string())
            .or_default()
            .set_lifetime(country, lifetime);
        state.say(Change::Lifetime {
            origin: origin.to_string(),
            country,
            lifetime,
        });
        Ok(())
    }

    fn follow(&self, _shutdown: CancellationToken, mut hear: Hear<Change>) {
        hear(Heard::Subscribed);
        self.lock().followers.push(hear);
    }
}
