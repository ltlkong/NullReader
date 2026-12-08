//! The registry as a process holds it ([`Directory`]), kept by what instances say.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use arc_swap::ArcSwap;
use tokio::sync::{Notify, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::heartbeat::LIFE;
use super::{Loaded, Registration, RegistryStore, Said, Snapshot};
use crate::held::{self, Follow};
use crate::stores::BusError;

/// The registry as this process holds it.
#[derive(Debug, Clone)]
pub struct Directory {
    snapshot: Arc<ArcSwap<Snapshot>>,
    changed: Arc<watch::Sender<()>>,
}

impl Directory {
    /// Follow the registry's store and keep it until `shutdown`.
    pub async fn start(store: Arc<dyn RegistryStore>, shutdown: CancellationToken) -> Self {
        let directory = Self::fixed(Snapshot::default());
        let registry = HeldRegistry {
            store: store.clone(),
            live: Arc::default(),
            shown: directory.clone(),
            expiries: Arc::new(Notify::new()),
        };
        tokio::spawn(registry.clone().expire(shutdown.clone()));
        let token = shutdown.clone();
        held::follow(registry, move |hear| store.follow(token, hear), shutdown).await;
        directory
    }

    /// The view as it is now.
    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.load_full()
    }

    /// Told each time the view changes from now on (`changed().await`).
    pub fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// A directory that always shows `snapshot` and never changes.
    pub fn fixed(snapshot: Snapshot) -> Self {
        Self {
            snapshot: Arc::new(ArcSwap::from_pointee(snapshot)),
            changed: Arc::new(watch::channel(()).0),
        }
    }
}

/// What keeps a [`Directory`]: the registrations held, each with when it expires.
#[derive(Clone)]
pub(crate) struct HeldRegistry {
    store: Arc<dyn RegistryStore>,
    live: Arc<Mutex<Live>>,
    shown: Directory,
    /// Told when what is held changed, so the earliest expiry is looked at again.
    expiries: Arc<Notify>,
}

impl HeldRegistry {
    /// Show what is held, and tell who waits.
    fn show(&self, live: &Live) {
        self.shown.snapshot.store(Arc::new(live.snapshot()));
        self.shown.changed.send_replace(());
        self.expiries.notify_one();
    }

    /// Drop each registration as it expires while what is held is kept by what is heard, until
    /// `shutdown`.
    async fn expire(self, shutdown: CancellationToken) {
        loop {
            let earliest = {
                let live = self.lock();
                live.kept.then(|| live.earliest_expiry()).flatten()
            };
            tokio::select! {
                () = shutdown.cancelled() => return,
                () = crate::time::until_or_told(earliest, &self.expiries) => {
                    let mut live = self.lock();
                    if live.expire(Instant::now()) {
                        self.show(&live);
                    }
                }
            }
        }
    }

    /// Read the registration under `key`, a beat of an instance not held.
    async fn read_one(self, key: String) {
        match self.store.load_one(&key).await {
            Ok(Some(entry)) => {
                let mut live = self.lock();
                live.insert(key, entry, Instant::now());
                self.show(&live);
            }
            Ok(None) => {}
            Err(err) if err.is_unreached() => {
                tracing::warn!(error = %crate::error::chain(&err), "a registration was not read");
            }
            Err(err) => {
                tracing::error!(error = %crate::error::chain(&err), "a registration was not read");
            }
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Live> {
        self.live.lock().expect("live lock")
    }
}

/// The registrations, kept by what instances say.
impl Follow for HeldRegistry {
    type Change = Said;

    async fn read(&self) -> Result<(), BusError> {
        let loaded = self.store.load().await?;
        let mut live = self.lock();
        live.replace(loaded, Instant::now());
        live.kept = true;
        self.show(&live);
        Ok(())
    }

    fn lost(&self) {
        self.lock().kept = false;
        self.expiries.notify_one();
    }

    fn apply(&self, said: Said) {
        let mut live = self.lock();
        match live.hear(said, Instant::now()) {
            Applied::Changed => self.show(&live),
            Applied::Same => {}
            Applied::Unknown(key) => {
                drop(live);
                tokio::spawn(self.clone().read_one(key));
            }
        }
    }
}

/// What hearing a message did to what is held.
#[derive(Debug, PartialEq, Eq)]
enum Applied {
    Changed,
    /// Only an expiry moved.
    Same,
    /// A beat of an instance not held.
    Unknown(String),
}

/// The registrations held, each with when it expires unless its instance beats again.
#[derive(Default)]
pub(crate) struct Live {
    entries: HashMap<String, (Registration, Instant)>,
    /// Kept by what is heard: read since the subscription was last made, and not lost since.
    kept: bool,
}

impl Live {
    fn replace(&mut self, loaded: Vec<(String, Loaded)>, now: Instant) {
        self.entries = loaded
            .into_iter()
            .map(|(key, l)| (key, (l.registration, now + l.left)))
            .collect();
    }

    fn insert(&mut self, key: String, loaded: Loaded, now: Instant) {
        self.entries
            .insert(key, (loaded.registration, now + loaded.left));
    }

    /// Apply what an instance said.
    fn hear(&mut self, said: Said, now: Instant) -> Applied {
        let lives_until = now + LIFE;
        match said {
            Said::Up { registration } => {
                self.entries
                    .insert(registration.key(), (registration, lives_until));
                Applied::Changed
            }
            Said::Beat { key, status } => {
                let Some((registration, until)) = self.entries.get_mut(&key) else {
                    return Applied::Unknown(key);
                };
                *until = lives_until;
                match (registration, status) {
                    (Registration::Scraper { status: held, .. }, Some(status))
                        if *held != status =>
                    {
                        *held = status;
                        Applied::Changed
                    }
                    _ => Applied::Same,
                }
            }
            Said::Down { key } => match self.entries.remove(&key) {
                Some(_) => Applied::Changed,
                None => Applied::Same,
            },
        }
    }

    fn earliest_expiry(&self) -> Option<Instant> {
        self.entries.values().map(|(_, until)| *until).min()
    }

    /// Drop what expired; whether anything was.
    fn expire(&mut self, now: Instant) -> bool {
        let before = self.entries.len();
        self.entries.retain(|_, (_, until)| *until > now);
        self.entries.len() != before
    }

    fn snapshot(&self) -> Snapshot {
        Snapshot::build(self.entries.values().map(|(r, _)| r.clone()).collect())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/registry/held.rs"]
mod tests;
