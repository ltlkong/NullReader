use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use nr_shared::held::weigh::weight;
use nr_shared::model::{ProxyRef, WarmKey};
use nr_shared::registry::Changes;
use tokio::sync::Notify;
use tokio::time::Instant;

use super::sweeper::Expiring;

/// Origins reached recently, each through its exit, forgotten `ttl` after it was last touched (by
/// the sweeper, [`super::spawn_sweeper`], when it expires).
pub(crate) struct RecentWarm {
    ttl: Duration,
    /// What the warm states kept may weigh in all ([`nr_shared::held::weigh::weight`]).
    most_bytes: u64,
    seen: Mutex<Seen>,
    /// Told whenever the warm states listed may have changed.
    changes: Changes,
    filled: Arc<Notify>,
}

impl std::fmt::Debug for RecentWarm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecentWarm")
            .field("ttl", &self.ttl)
            .field("most_bytes", &self.most_bytes)
            .field("changes", &self.changes)
            .field("filled", &self.filled)
            .finish_non_exhaustive()
    }
}

/// What tells two warm states apart.
type Id = (String, Option<(String, Option<String>)>);

fn id_of(origin: &str, proxy: Option<&ProxyRef>) -> Id {
    (
        origin.to_string(),
        proxy.map(|p| (p.id.clone(), p.url.clone())),
    )
}

/// The warm states kept, each with when it was last touched, and what they weigh.
#[derive(Default)]
struct Seen {
    at: HashMap<Id, (WarmKey, Instant)>,
    bytes: u64,
}

impl Seen {
    /// Forget the states `keep` refuses, and what they weighed.
    fn retain(&mut self, mut keep: impl FnMut(&Instant) -> bool) {
        let bytes = &mut self.bytes;
        self.at.retain(|_, (key, at)| {
            let kept = keep(at);
            if !kept {
                *bytes -= u64::from(weight(key, at));
            }
            kept
        });
    }
}

impl RecentWarm {
    /// Warm states kept `ttl` after they were last touched, `most_bytes` of them at most.
    pub(crate) fn new(ttl: Duration, most_bytes: u64) -> Self {
        Self {
            ttl,
            most_bytes,
            seen: Mutex::new(Seen::default()),
            changes: Changes::default(),
            filled: Arc::default(),
        }
    }

    /// Told whenever what [`Self::keys`] lists may have changed.
    pub(crate) fn changes(&self) -> Changes {
        self.changes.clone()
    }

    fn seen(&self) -> MutexGuard<'_, Seen> {
        self.seen.lock().expect("seen lock")
    }

    /// `key` reached now: kept, its exit as it went out this time.
    pub(crate) fn touch(&self, key: WarmKey) {
        let now = Instant::now();
        let id = id_of(&key.origin, key.exit.as_ref().map(|e| &e.proxy));
        let mut seen = self.seen();
        if seen.at.is_empty() {
            self.filled.notify_one();
        }
        if let Some(held) = seen.at.get_mut(&id) {
            *held = (key, now);
            return;
        }
        seen.bytes += u64::from(weight(&key, &now));
        seen.at.insert(id, (key, now));
        self.changes.changed();
        if seen.bytes > self.most_bytes {
            seen.retain(|at| now.saturating_duration_since(*at) < self.ttl);
            while seen.bytes > self.most_bytes {
                let Some(stalest) = seen
                    .at
                    .iter()
                    .min_by_key(|(_, (_, at))| *at)
                    .map(|(id, _)| id.clone())
                else {
                    break;
                };
                if let Some((key, at)) = seen.at.remove(&stalest) {
                    seen.bytes -= u64::from(weight(&key, &at));
                }
            }
        }
    }

    /// Whether `origin` through `proxy` (none: directly) is kept: touched within `ttl`.
    pub(crate) fn holds(&self, origin: &str, proxy: Option<&ProxyRef>) -> bool {
        let now = Instant::now();
        self.seen()
            .at
            .get(&id_of(origin, proxy))
            .is_some_and(|(_, at)| now.saturating_duration_since(*at) < self.ttl)
    }

    /// The warm states kept, in a fixed order, for the registry.
    pub(crate) fn keys(&self) -> Vec<WarmKey> {
        let now = Instant::now();
        let seen = self.seen();
        let mut keys: Vec<WarmKey> = seen
            .at
            .values()
            .filter(|(_, at)| now.saturating_duration_since(*at) < self.ttl)
            .map(|(key, _)| key.clone())
            .collect();
        super::in_order(&mut keys);
        keys
    }
}

impl Expiring for RecentWarm {
    fn next_expiry(&self) -> Option<Instant> {
        self.seen()
            .at
            .values()
            .map(|(_, at)| *at)
            .min()
            .map(|at| at + self.ttl)
    }

    fn sweep(&self) {
        let now = Instant::now();
        let mut seen = self.seen();
        let before = seen.at.len();
        seen.retain(|at| now.saturating_duration_since(*at) < self.ttl);
        if seen.at.len() != before {
            self.changes.changed();
        }
    }

    fn filled(&self) -> Arc<Notify> {
        self.filled.clone()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/warm/recent.rs"]
mod tests;
