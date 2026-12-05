//! The proxy pool's store in memory ([`nr_shared::proxy_pool`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::bus::{BusError, Hear, Heard};
use nr_shared::model::{ExitBinding, GroupKey, ProxyKind, ProxySeed, ScraperKind};
use nr_shared::proxy_pool::{
    DOWN_MS, ExitBound, FIRST_REFUSED_MS, FIRST_SLOW_MS, LEFT_OUT_MS, MOST_REFUSED_MS,
    MOST_SLOW_MS, MarkChange, MarkSet, ProxyState, ProxyStore, REFUSED_REMEMBERED_MS,
    SLOW_REMEMBERED_MS, SeedMarks, SeedUsage, SeedWritten, SiteMark, usage_window,
};
use nr_shared::time::Clock;

/// The proxy pool's store in process memory, for tests.
pub struct MemoryProxyStore {
    clock: Clock,
    state: Mutex<State>,
    /// Every call fails, as with Valkey down.
    pub down: AtomicBool,
}

#[derive(Default)]
struct State {
    seeds: HashMap<String, ProxyState>,
    seed_file_loaded: bool,
    /// Marks set whole for a seed by `marked`, read as they are.
    given_marks: HashMap<String, SeedMarks>,
    /// (seed or group key, origin, window) -> uses.
    uses: HashMap<(String, String, u64), u64>,
    /// seed -> when it was last used.
    last_used: HashMap<String, u64>,
    /// seed -> each step running through it, by item, with its lease end.
    running: HashMap<String, HashMap<String, u64>>,
    /// Each set's fields -> when the mark ends.
    marks: HashMap<MarkSet, HashMap<String, u64>>,
    /// (set, seed) -> when its mark that doubles (a slowing, a refusal) was last set and for how
    /// long.
    doublings: HashMap<(MarkSet, String), (u64, u64)>,
    /// (kind, origin) -> the exit and until when it is kept.
    exits: HashMap<(String, String), (ExitBinding, u64)>,
    seed_followers: Vec<Hear<SeedWritten>>,
    mark_followers: Vec<Hear<MarkChange>>,
    exit_followers: Vec<Hear<ExitBound>>,
}

impl State {
    fn ranked(&self) -> Vec<ProxyState> {
        let mut healthy: Vec<ProxyState> = self
            .seeds
            .values()
            .filter(|s| s.healthy && s.speed_ms.is_some())
            .cloned()
            .collect();
        healthy.sort_by(|a, b| (a.speed_ms, &a.seed.id).cmp(&(b.speed_ms, &b.seed.id)));
        healthy
    }

    fn mark(&mut self, set: MarkSet, field: &str, ends_at_ms: u64) {
        self.marks
            .entry(set.clone())
            .or_default()
            .insert(field.to_string(), ends_at_ms);
        for hear in &mut self.mark_followers {
            hear(Heard::Change(MarkChange::Set {
                set: set.clone(),
                field: field.to_string(),
                ends_at_ms,
            }));
        }
    }

    /// Set a mark that doubles on seed `id` in `set`, as the Valkey store's script sets it.
    fn double(
        &mut self,
        set: MarkSet,
        id: &str,
        said: Option<u64>,
        [first, most, remembered]: [u64; 3],
        now_ms: u64,
    ) -> u64 {
        let on = self
            .marks
            .get(&set)
            .and_then(|f| f.get(id))
            .is_some_and(|until| *until > now_ms);
        if on {
            return 0;
        }
        let key = (set.clone(), id.to_string());
        let doubled = match self.doublings.get(&key) {
            Some((set_at, ms)) if now_ms < set_at + ms + remembered => (ms * 2).min(most),
            _ => first,
        };
        let ms = said.map_or(doubled, |said| said.min(most)).max(1);
        self.doublings.insert(key, (now_ms, ms));
        self.mark(set, id, now_ms + ms);
        ms
    }

    /// Forget the mark that doubles on seed `id` in `set` and its doubling, unless it was set after
    /// `started_at_ms`.
    fn forget(&mut self, set: MarkSet, id: &str, started_at_ms: u64) -> bool {
        let key = (set.clone(), id.to_string());
        if self
            .doublings
            .get(&key)
            .is_some_and(|(set_at, _)| *set_at > started_at_ms)
        {
            return false;
        }
        self.doublings.remove(&key);
        self.unmark(set, id);
        true
    }

    fn unmark(&mut self, set: MarkSet, field: &str) {
        let removed = self
            .marks
            .get_mut(&set)
            .is_some_and(|f| f.remove(field).is_some());
        if removed {
            for hear in &mut self.mark_followers {
                hear(Heard::Change(MarkChange::Removed {
                    set: set.clone(),
                    field: field.to_string(),
                }));
            }
        }
    }

    fn written(&mut self, id: &str) {
        let state = self.seeds.get(id).cloned().map(Box::new);
        for hear in &mut self.seed_followers {
            hear(Heard::Change(SeedWritten {
                id: id.to_string(),
                state: state.clone(),
            }));
        }
    }
}

impl std::fmt::Debug for MemoryProxyStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryProxyStore").finish_non_exhaustive()
    }
}

impl MemoryProxyStore {
    /// No seed, nothing used, marked or kept; the exits kept end by `clock`.
    pub fn new(clock: Clock) -> Self {
        Self {
            clock,
            state: Mutex::default(),
            down: AtomicBool::new(false),
        }
    }

    /// Store `state` as it is.
    #[must_use]
    pub fn with(self, state: ProxyState) -> Self {
        self.lock().seeds.insert(state.seed.id.clone(), state);
        self
    }

    /// The marks on the seed `id` as given, whatever was set on it.
    #[must_use]
    pub fn marked(self, id: &str, marks: SeedMarks) -> Self {
        self.lock().given_marks.insert(id.into(), marks);
        self
    }

    /// The steps running through each seed, as the task writes keep them, in place of those held.
    pub fn set_running(&self, running: HashMap<String, HashMap<String, u64>>) {
        self.lock().running = running;
    }

    /// The seed `id` as stored.
    pub fn stored(&self, id: &str) -> Option<ProxyState> {
        self.lock().seeds.get(id).cloned()
    }

    /// Fails as the store does when Valkey is down.
    fn up(&self) -> Result<(), BusError> {
        if self.down.load(Ordering::SeqCst) {
            Err(BusError::Unreached("valkey down".into()))
        } else {
            Ok(())
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("the proxies' state lock")
    }
}

#[async_trait]
impl ProxyStore for MemoryProxyStore {
    async fn get(&self, id: &str) -> Result<Option<ProxyState>, BusError> {
        self.up()?;
        Ok(self.lock().seeds.get(id).cloned())
    }

    async fn list(&self) -> Result<Vec<ProxyState>, BusError> {
        self.up()?;
        let mut states: Vec<ProxyState> = self.lock().seeds.values().cloned().collect();
        states.sort_by(|a, b| a.seed.id.cmp(&b.seed.id));
        Ok(states)
    }

    async fn put(&self, state: &ProxyState) -> Result<(), BusError> {
        self.up()?;
        let mut s = self.lock();
        s.seeds.insert(state.seed.id.clone(), state.clone());
        s.written(&state.seed.id);
        Ok(())
    }

    async fn put_if_absent(&self, state: &ProxyState) -> Result<bool, BusError> {
        self.up()?;
        let mut s = self.lock();
        if s.seeds.contains_key(&state.seed.id) {
            return Ok(false);
        }
        s.seeds.insert(state.seed.id.clone(), state.clone());
        Ok(true)
    }

    async fn seed_file_loaded(&self) -> Result<bool, BusError> {
        self.up()?;
        Ok(self.lock().seed_file_loaded)
    }

    async fn load_seed_file(
        &self,
        seeds: &[ProxySeed],
        _now_ms: u64,
    ) -> Result<Option<Vec<String>>, BusError> {
        self.up()?;
        let mut s = self.lock();
        if s.seed_file_loaded {
            return Ok(None);
        }
        s.seed_file_loaded = true;
        let mut added = Vec::new();
        for seed in seeds {
            if !s.seeds.contains_key(&seed.id) {
                s.seeds
                    .insert(seed.id.clone(), ProxyState::new(seed.clone()));
                added.push(seed.id.clone());
            }
        }
        Ok(Some(added))
    }

    async fn delete(&self, id: &str) -> Result<bool, BusError> {
        self.up()?;
        let mut s = self.lock();
        let removed = s.seeds.remove(id).is_some();
        s.last_used.remove(id);
        s.given_marks.remove(id);
        s.written(id);
        Ok(removed)
    }

    async fn fastest(&self, limit: usize) -> Result<Vec<ProxyState>, BusError> {
        self.up()?;
        let mut ranked = self.lock().ranked();
        ranked.truncate(limit);
        Ok(ranked)
    }

    async fn healthy(&self) -> Result<Vec<ProxyState>, BusError> {
        self.up()?;
        Ok(self.lock().ranked())
    }

    async fn record_use(
        &self,
        id: &str,
        group: &GroupKey,
        origin: &str,
        now_ms: u64,
    ) -> Result<(), BusError> {
        self.up()?;
        let mut s = self.lock();
        let window = usage_window(now_ms);
        *s.uses
            .entry((id.to_string(), origin.to_string(), window))
            .or_default() += 1;
        if group.named() {
            *s.uses
                .entry((group.to_string(), origin.to_string(), window))
                .or_default() += 1;
        }
        s.last_used.insert(id.to_string(), now_ms);
        Ok(())
    }

    async fn usage(
        &self,
        seeds: &[&ProxySeed],
        origin: &str,
        now_ms: u64,
    ) -> Result<Vec<SeedUsage>, BusError> {
        self.up()?;
        let s = self.lock();
        let window = usage_window(now_ms);
        let count = |key: String| {
            s.uses
                .get(&(key, origin.to_string(), window))
                .copied()
                .unwrap_or(0)
        };
        Ok(seeds
            .iter()
            .map(|seed| {
                let used = count(seed.id.clone());
                SeedUsage {
                    used,
                    group_used: match seed.group_key() {
                        group if group.named() => count(group.to_string()),
                        _ => used,
                    },
                    last_used_at_ms: s.last_used.get(&seed.id).copied(),
                    running: s.running.get(&seed.id).map_or(0, |steps| {
                        steps.values().filter(|end| **end > now_ms).count() as u64
                    }),
                }
            })
            .collect())
    }

    async fn slow(
        &self,
        id: &str,
        origin: &str,
        retry_after_ms: Option<u64>,
        now_ms: u64,
    ) -> Result<u64, BusError> {
        self.up()?;
        Ok(self.lock().double(
            MarkSet::Slowed(origin.to_string()),
            id,
            retry_after_ms,
            [FIRST_SLOW_MS, MOST_SLOW_MS, SLOW_REMEMBERED_MS],
            now_ms,
        ))
    }

    async fn refuse(&self, id: &str, origin: &str, now_ms: u64) -> Result<u64, BusError> {
        self.up()?;
        let mut s = self.lock();
        // A new exit each time: a rotating seed is never marked.
        if s.seeds
            .get(id)
            .is_some_and(|state| state.seed.kind == ProxyKind::Rotating)
        {
            return Ok(0);
        }
        Ok(s.double(
            MarkSet::Refused(origin.to_string()),
            id,
            None,
            [FIRST_REFUSED_MS, MOST_REFUSED_MS, REFUSED_REMEMBERED_MS],
            now_ms,
        ))
    }

    async fn passed(&self, id: &str, origin: &str, started_at_ms: u64) -> Result<bool, BusError> {
        self.up()?;
        let mut s = self.lock();
        let slowing = s.forget(MarkSet::Slowed(origin.to_string()), id, started_at_ms);
        let refusal = s.forget(MarkSet::Refused(origin.to_string()), id, started_at_ms);
        Ok(slowing && refusal)
    }

    async fn down(&self, id: &str, now_ms: u64) -> Result<(), BusError> {
        self.up()?;
        self.lock().mark(MarkSet::Down, id, now_ms + DOWN_MS);
        Ok(())
    }

    async fn leave_out(&self, group: &GroupKey, origin: &str, now_ms: u64) -> Result<(), BusError> {
        self.up()?;
        self.lock().mark(
            MarkSet::LeftOut(origin.to_string()),
            group.as_str(),
            now_ms + LEFT_OUT_MS,
        );
        Ok(())
    }

    async fn marks(&self, sets: &[MarkSet]) -> Result<Vec<HashMap<String, u64>>, BusError> {
        self.up()?;
        let s = self.lock();
        Ok(sets
            .iter()
            .map(|set| s.marks.get(set).cloned().unwrap_or_default())
            .collect())
    }

    async fn marks_of_seeds(
        &self,
        seeds: &[(&str, &GroupKey)],
        now_ms: u64,
    ) -> Result<Vec<SeedMarks>, BusError> {
        self.up()?;
        let s = self.lock();
        let on = |set: &MarkSet, field: &str| {
            s.marks
                .get(set)
                .and_then(|f| f.get(field))
                .copied()
                .filter(|until| *until > now_ms)
        };
        Ok(seeds
            .iter()
            .map(|(id, group)| {
                if let Some(given) = s.given_marks.get(*id) {
                    return given.clone();
                }
                let mut marks = SeedMarks {
                    down_ends_at_ms: on(&MarkSet::Down, id),
                    ..SeedMarks::default()
                };
                for set in s.marks.keys() {
                    match set {
                        MarkSet::Slowed(origin) => {
                            if let Some(ends_at_ms) = on(set, id) {
                                marks.slowed.push(SiteMark {
                                    origin: origin.clone(),
                                    ends_at_ms,
                                });
                            }
                        }
                        MarkSet::LeftOut(origin) => {
                            if let Some(ends_at_ms) = on(set, group.as_str()) {
                                marks.left_out.push(SiteMark {
                                    origin: origin.clone(),
                                    ends_at_ms,
                                });
                            }
                        }
                        MarkSet::Refused(origin) => {
                            if let Some(ends_at_ms) = on(set, id) {
                                marks.refused.push(SiteMark {
                                    origin: origin.clone(),
                                    ends_at_ms,
                                });
                            }
                        }
                        MarkSet::Down => {}
                    }
                }
                marks
            })
            .collect())
    }

    async fn origin_exit(
        &self,
        kind: &ScraperKind,
        origin: &str,
    ) -> Result<Option<(ExitBinding, Option<u64>)>, BusError> {
        self.up()?;
        let now = self.clock.now_ms();
        let key = (kind.as_str().to_string(), origin.to_string());
        Ok(self
            .lock()
            .exits
            .get(&key)
            .filter(|(_, until)| *until > now)
            .map(|(binding, until)| (binding.clone(), Some(until - now))))
    }

    async fn bind_origin(
        &self,
        kind: &ScraperKind,
        origin: &str,
        binding: &ExitBinding,
        ttl_ms: u64,
    ) -> Result<(), BusError> {
        self.up()?;
        let until = self.clock.now_ms() + ttl_ms;
        let mut s = self.lock();
        s.exits.insert(
            (kind.as_str().to_string(), origin.to_string()),
            (binding.clone(), until),
        );
        let bound = ExitBound {
            scraper: kind.as_str().to_string(),
            origin: origin.to_string(),
            kept: Some(Box::new((binding.clone(), Some(ttl_ms)))),
        };
        for hear in &mut s.exit_followers {
            hear(Heard::Change(bound.clone()));
        }
        Ok(())
    }

    fn follow_seeds(&self, _shutdown: CancellationToken, mut hear: Hear<SeedWritten>) {
        hear(Heard::Subscribed);
        self.lock().seed_followers.push(hear);
    }

    fn follow_marks(&self, _shutdown: CancellationToken, mut hear: Hear<MarkChange>) {
        hear(Heard::Subscribed);
        self.lock().mark_followers.push(hear);
    }

    fn follow_exits(&self, _shutdown: CancellationToken, mut hear: Hear<ExitBound>) {
        hear(Heard::Subscribed);
        self.lock().exit_followers.push(hear);
    }
}
