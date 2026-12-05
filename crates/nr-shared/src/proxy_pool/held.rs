//! What the proxy pool's readers hold in memory ([`crate::held`]), kept by what their writers say.

use std::collections::HashMap;
use std::sync::Arc;

use arc_swap::ArcSwapOption;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::choice::MAX_CANDIDATES;
use super::{
    ExitBound, MarkChange, MarkSet, ProxyState, ProxyStore, SeedWritten, SiteMarks, ranked_speed,
};
use crate::bus::BusError;
use crate::held::{self, Follow, Held};
use crate::model::{ExitBinding, GroupKey, ScraperKind};
use crate::time::Clock;

/// The healthy seeds, fastest first, as the seeds' writes leave them.
#[derive(Clone)]
pub struct HeldSeeds {
    store: Arc<dyn ProxyStore>,
    /// Once followed, the seeds as last read and kept by the writes heard, swapped whole by the
    /// follower, their one writer.
    held: Arc<ArcSwapOption<Vec<ProxyState>>>,
    /// Told each time the seeds held change.
    changed: Arc<watch::Sender<()>>,
}

impl std::fmt::Debug for HeldSeeds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldSeeds").finish_non_exhaustive()
    }
}

impl HeldSeeds {
    /// The healthy seeds of `store`, read for each ask until followed.
    pub fn new(store: Arc<dyn ProxyStore>) -> Self {
        Self {
            store,
            held: Arc::default(),
            changed: Arc::new(watch::channel(()).0),
        }
    }

    /// Told each time the seeds held change from now on.
    pub(crate) fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// The `limit` fastest healthy seeds: held, else read.
    pub(crate) async fn fastest(&self, limit: usize) -> Result<Vec<ProxyState>, BusError> {
        match self.held.load_full() {
            Some(seeds) => Ok(seeds.iter().take(limit).cloned().collect()),
            None => self.store.fastest(limit).await,
        }
    }

    /// The healthy seeds, fastest first.
    ///
    /// # Errors
    /// `BusError` when they are not held and cannot be read from the store.
    pub async fn ranked(&self) -> Result<Arc<Vec<ProxyState>>, BusError> {
        match self.held.load_full() {
            Some(seeds) => Ok(seeds),
            None => Ok(Arc::new(self.store.fastest(MAX_CANDIDATES).await?)),
        }
    }

    /// Hold the healthy seeds, kept by the writes heard, until `shutdown` ([`held::follow`]).
    pub async fn follow(&self, shutdown: CancellationToken) {
        let store = self.store.clone();
        let token = shutdown.clone();
        held::follow(
            self.clone(),
            move |hear| store.follow_seeds(token, hear),
            shutdown,
        )
        .await;
    }
}

/// Every write is the seed's whole state, so the last one heard is the seed as it is.
impl Follow for HeldSeeds {
    type Change = SeedWritten;

    async fn read(&self) -> Result<(), BusError> {
        let read = self.store.healthy().await?;
        self.held.store(Some(Arc::new(read)));
        self.changed.send_replace(());
        Ok(())
    }

    fn apply(&self, written: SeedWritten) {
        if let Some(held) = self.held.load_full() {
            let mut seeds = Vec::clone(&held);
            apply(&mut seeds, written);
            self.held.store(Some(Arc::new(seeds)));
            self.changed.send_replace(());
        }
    }
}

/// A seed written, into the healthy seeds: in by its speed while healthy, else out.
fn apply(seeds: &mut Vec<ProxyState>, SeedWritten { id, state }: SeedWritten) {
    seeds.retain(|s| s.seed.id != id);
    let Some(state) = state.map(|s| *s) else {
        return;
    };
    let Some(speed) = ranked_speed(&state) else {
        return;
    };
    let at = seeds.partition_point(|s| {
        (s.speed_ms.unwrap_or(u64::MAX), s.seed.id.as_str()) < (speed, state.seed.id.as_str())
    });
    seeds.insert(at, state);
}

/// A set of marks as held: field -> when its mark ends (unix ms).
type Marks = Arc<HashMap<String, u64>>;

/// The marks on seeds, as the chooser ranks by them.
#[derive(Clone)]
pub(crate) struct HeldMarks {
    store: Arc<dyn ProxyStore>,
    clock: Clock,
    held: Arc<Held<MarkSet, Marks>>,
}

impl HeldMarks {
    /// Holding sets of marks that weigh `bytes` in all.
    pub(crate) fn new(store: Arc<dyn ProxyStore>, clock: Clock, bytes: u64) -> Self {
        Self {
            store,
            clock,
            held: Arc::new(Held::new(bytes)),
        }
    }

    /// Hold the marks read, kept by the writes heard, until `shutdown`.
    pub(crate) async fn follow(&self, shutdown: CancellationToken) {
        let store = self.store.clone();
        let token = shutdown.clone();
        held::follow(
            self.clone(),
            move |hear| store.follow_marks(token, hear),
            shutdown,
        )
        .await;
    }

    /// The marks on each seed (id, group key) for a site at `now_ms`, in the order given: held,
    /// else read.
    pub(crate) async fn on_origin(
        &self,
        seeds: &[(&str, &GroupKey)],
        origin: &str,
        now_ms: u64,
    ) -> Result<Vec<SiteMarks>, BusError> {
        if seeds.is_empty() {
            return Ok(Vec::new());
        }
        let sets = [
            MarkSet::LeftOut(origin.to_string()),
            MarkSet::Down,
            MarkSet::Slowed(origin.to_string()),
            MarkSet::Refused(origin.to_string()),
        ];
        let read = self
            .held
            .get_or_read_all(&sets, |missing| async move {
                let read = self.store.marks(&missing).await?;
                Ok::<_, BusError>(read.into_iter().map(Arc::new).collect())
            })
            .await?;
        let [left_out, down, slowed, refused] = &read[..] else {
            unreachable!("one per set");
        };
        let on = |set: &Marks, field: &str| set.get(field).is_some_and(|end| *end > now_ms);
        Ok(seeds
            .iter()
            .map(|(id, group)| SiteMarks {
                left_out: on(left_out, group.as_str()),
                down: on(down, id),
                slowed: on(slowed, id),
                refused: on(refused, id),
            })
            .collect())
    }
}

/// The marks as held, kept by the writes heard.
impl Follow for HeldMarks {
    type Change = MarkChange;

    async fn read(&self) -> Result<(), BusError> {
        self.held.read_afresh();
        Ok(())
    }

    fn apply(&self, change: MarkChange) {
        let held = &self.held;
        match change {
            MarkChange::Removed { set, field } => held.change(&set, |marks| {
                Arc::make_mut(marks).remove(&field);
            }),
            MarkChange::Set {
                set,
                field,
                ends_at_ms,
            } => {
                let now = self.clock.now_ms();
                held.change(&set, |marks| {
                    let marks = Arc::make_mut(marks);
                    marks.retain(|_, ends| *ends > now);
                    marks.insert(field, ends_at_ms);
                });
            }
        }
    }
}

/// A site's recent exit is kept at most this long.
pub const SITE_MAX_MS: u64 = 30 * 60 * 1000;

/// A binding as held: until when it is kept (unix ms).
type Kept = Option<Arc<(ExitBinding, u64)>>;

/// Held by kind (the scraper kind's name) and origin.
type SiteKey = (String, String);

/// The exits kinds' recent successes on each origin went through (a site's recent exit), held in
/// memory by kind and origin when followed.
#[derive(Clone)]
pub struct HeldExits {
    store: Arc<dyn ProxyStore>,
    clock: Clock,
    held: Arc<Held<SiteKey, Kept>>,
}

impl std::fmt::Debug for HeldExits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HeldExits")
            .field("clock", &self.clock)
            .field("held", &self.held)
            .finish_non_exhaustive()
    }
}

impl HeldExits {
    /// Holding exits that weigh `bytes` in all.
    pub fn new(store: Arc<dyn ProxyStore>, clock: Clock, bytes: u64) -> Self {
        Self {
            store,
            clock,
            held: Arc::new(Held::new(bytes)),
        }
    }

    /// Hold the exits read, kept by the writes heard, until `shutdown`.
    pub async fn follow(&self, shutdown: CancellationToken) {
        let store = self.store.clone();
        let token = shutdown.clone();
        held::follow(
            self.clone(),
            move |hear| store.follow_exits(token, hear),
            shutdown,
        )
        .await;
    }

    /// The exit `kind`'s recent success on `origin` went through, while it is kept: held, else
    /// read.
    ///
    /// # Errors
    /// [`BusError`] when it is not held and the store cannot be read, or what it holds does not
    /// decode.
    pub async fn of(
        &self,
        kind: &ScraperKind,
        origin: &str,
    ) -> Result<Option<ExitBinding>, BusError> {
        let key = (kind.as_str().to_string(), origin.to_string());
        let read = async {
            let read = self.store.origin_exit(kind, origin).await?;
            Ok::<_, BusError>(kept(read, self.clock.now_ms()))
        };
        let kept = self.held.get_or_read(&key, read).await?;
        Ok(kept
            .filter(|k| k.1 > self.clock.now_ms())
            .map(|k| k.0.clone()))
    }

    /// Keep `b` as the exit `kind`'s recent success on `origin` went through.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn keep(
        &self,
        kind: &ScraperKind,
        origin: &str,
        b: &ExitBinding,
        now_ms: u64,
    ) -> Result<(), BusError> {
        self.store
            .bind_origin(kind, origin, b, b.ttl_ms(now_ms, SITE_MAX_MS))
            .await
    }
}

/// The exits as held, kept by the writes heard.
impl Follow for HeldExits {
    type Change = ExitBound;

    async fn read(&self) -> Result<(), BusError> {
        self.held.read_afresh();
        Ok(())
    }

    fn apply(&self, bound: ExitBound) {
        let read = bound.kept.map(|r| *r);
        self.held.set(
            &(bound.scraper, bound.origin),
            kept(read, self.clock.now_ms()),
        );
    }
}

/// A binding read or heard, with the ms it is kept (`None`: no end), as held: until when.
fn kept(read: Option<(ExitBinding, Option<u64>)>, now_ms: u64) -> Kept {
    let (binding, left_ms) = read?;
    let until = match left_ms {
        None => u64::MAX,
        Some(left) => now_ms + left,
    };
    Some(Arc::new((binding, until)))
}

#[cfg(test)]
#[path = "../../tests/unit/proxy_pool/held.rs"]
mod tests;
