//! The registry's store in memory ([`nr_shared::registry`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use nr_shared::registry::{Loaded, Registration, RegistryStore, Said};
use nr_shared::stores::{BusError, Hear, Heard};

/// The registry in process memory, for tests.
#[derive(Default)]
pub struct MemoryRegistryStore {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    entries: HashMap<String, (Registration, Instant)>,
    followers: Vec<Hear<Said>>,
}

impl State {
    fn say(&mut self, said: &Said) {
        for hear in &mut self.followers {
            hear(Heard::Change(said.clone()));
        }
    }

    fn loaded(&self, key: &str, now: Instant) -> Option<Loaded> {
        let (registration, until) = self.entries.get(key)?;
        (*until > now).then(|| Loaded {
            registration: registration.clone(),
            left: *until - now,
        })
    }
}

impl std::fmt::Debug for MemoryRegistryStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryRegistryStore")
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl RegistryStore for MemoryRegistryStore {
    async fn beat(
        &self,
        registration: &Registration,
        life: Duration,
        said: &Said,
    ) -> Result<(), BusError> {
        let mut state = self.state.lock().unwrap();
        state.entries.insert(
            registration.key(),
            (registration.clone(), Instant::now() + life),
        );
        state.say(said);
        Ok(())
    }

    async fn withdraw(&self, key: &str) -> Result<(), BusError> {
        let mut state = self.state.lock().unwrap();
        state.entries.remove(key);
        state.say(&Said::Down {
            key: key.to_string(),
        });
        Ok(())
    }

    async fn load(&self) -> Result<Vec<(String, Loaded)>, BusError> {
        let state = self.state.lock().unwrap();
        let now = Instant::now();
        Ok(state
            .entries
            .keys()
            .filter_map(|key| Some((key.clone(), state.loaded(key, now)?)))
            .collect())
    }

    async fn load_one(&self, key: &str) -> Result<Option<Loaded>, BusError> {
        Ok(self.state.lock().unwrap().loaded(key, Instant::now()))
    }

    fn follow(&self, _shutdown: CancellationToken, mut hear: Hear<Said>) {
        hear(Heard::Subscribed);
        self.state.lock().unwrap().followers.push(hear);
    }
}
