//! Leases in process memory ([`nr_shared::lease`]), with the same semantics as the Valkey ones.

use std::collections::{BTreeSet, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use tokio::time::Instant;

use nr_shared::bus::BusError;
use nr_shared::lease::LeaseStore;

/// The leases in memory.
#[derive(Debug, Default)]
pub struct MemoryLeaseStore {
    /// Every name offered.
    names: Mutex<BTreeSet<String>>,
    /// Each name held: its holder and the end of its life.
    leases: Mutex<HashMap<String, (String, Instant)>>,
    /// The store does not answer (a Valkey that is away).
    away: AtomicBool,
}

impl MemoryLeaseStore {
    /// Who holds `name` now, if anyone.
    pub fn holder(&self, name: &str) -> Option<String> {
        self.leases
            .lock()
            .unwrap()
            .get(name)
            .filter(|(_, until)| *until > Instant::now())
            .map(|(holder, _)| holder.clone())
    }

    /// `holder` holds `name` for `life` from now, whoever held it.
    pub fn seize(&self, name: &str, holder: &str, life: Duration) {
        self.leases.lock().unwrap().insert(
            name.to_string(),
            (holder.to_string(), Instant::now() + life),
        );
    }

    /// The store answers nothing while `away`: every call fails ([`BusError::Unreached`]).
    pub fn set_away(&self, away: bool) {
        self.away.store(away, Ordering::Relaxed);
    }

    fn answers(&self) -> Result<(), BusError> {
        if self.away.load(Ordering::Relaxed) {
            return Err(BusError::Unreached("the leases' store is away".into()));
        }
        Ok(())
    }
}

#[async_trait]
impl LeaseStore for MemoryLeaseStore {
    async fn take(&self, name: &str, holder: &str, life: Duration) -> Result<bool, BusError> {
        self.answers()?;
        self.names.lock().unwrap().insert(name.to_string());
        let mut leases = self.leases.lock().unwrap();
        if leases
            .get(name)
            .is_some_and(|(_, until)| *until > Instant::now())
        {
            return Ok(false);
        }
        leases.insert(
            name.to_string(),
            (holder.to_string(), Instant::now() + life),
        );
        Ok(true)
    }

    async fn renew(&self, name: &str, holder: &str, life: Duration) -> Result<bool, BusError> {
        self.answers()?;
        let mut leases = self.leases.lock().unwrap();
        match leases.get_mut(name) {
            Some((owner, until)) if owner == holder && *until > Instant::now() => {
                *until = Instant::now() + life;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn give_back(&self, name: &str, holder: &str) -> Result<(), BusError> {
        self.answers()?;
        let mut leases = self.leases.lock().unwrap();
        if leases.get(name).is_some_and(|(owner, _)| owner == holder) {
            leases.remove(name);
        }
        Ok(())
    }

    async fn taken(&self, prefix: &str) -> Result<Vec<String>, BusError> {
        self.answers()?;
        Ok(self
            .names
            .lock()
            .unwrap()
            .iter()
            .filter(|name| name.starts_with(prefix))
            .cloned()
            .collect())
    }
}
