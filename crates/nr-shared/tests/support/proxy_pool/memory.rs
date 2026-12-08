//! The proxy pool's store in memory ([`nr_shared::proxy_pool`]).

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::model::{GroupKey, ProxyKind, ProxyRef, ProxySeed, ScraperKind, SiteToken};
use nr_shared::proxy_pool::{
    DOWN_MS, ExitAddress, ExitBound, FIRST_REFUSED_MS, FIRST_SLOW_MS, LEFT_OUT_MS, Limits,
    MOST_REFUSED_MS, MOST_SLOW_MS, MarkChange, MarkSet, Probe, ProxyState, ProxyStore,
    REFUSED_REMEMBERED_MS, SLOW_REMEMBERED_MS, SeedMarks, SeedUsage, SeedWritten, SiteMark,
    SiteTokens, TokenDrop, TokenTake, doubled_ms, fresh_token, outlives_pass, usage_window,
};
use nr_shared::stores::{BusError, Hear, Heard};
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
    /// (exit's address or group key, origin, window) -> uses.
    uses: HashMap<(String, String, u64), u64>,
    /// seed -> when it was last used.
    last_used: HashMap<String, u64>,
    /// exit's address (as the store keys it) -> each step running through it, by item, with its
    /// lease end.
    running: HashMap<String, HashMap<String, u64>>,
    /// Each set's fields -> when the mark ends.
    marks: HashMap<MarkSet, HashMap<String, u64>>,
    /// (set, seed) -> when its mark that doubles (a slowing, a refusal, a seed held up) was last
    /// set and for how long.
    doublings: HashMap<(MarkSet, String), (u64, u64)>,
    /// (kind, origin) -> the exit and until when it is kept.
    exits: HashMap<(String, String), (ProxyRef, u64)>,
    /// origin -> the site's tokens of the rotating seeds, each as its address, with when it was
    /// given and when its window ends.
    tokens: HashMap<String, HashMap<ExitAddress, (u64, u64)>>,
    seed_followers: Vec<Hear<SeedWritten>>,
    mark_followers: Vec<Hear<MarkChange>>,
    exit_followers: Vec<Hear<ExitBound>>,
}

impl State {
    /// Whether seed `id` is stored as a rotating seed, which is never marked slowed or refused: its
    /// site token is dropped instead.
    fn rotating(&self, id: &str) -> bool {
        self.seeds
            .get(id)
            .is_some_and(|state| state.seed.kind == ProxyKind::Rotating)
    }

    /// Uses of the address keyed `address` against `origin` in `window`.
    fn used(&self, address: &str, origin: &str, window: u64) -> u64 {
        self.uses
            .get(&(address.to_string(), origin.to_string(), window))
            .copied()
            .unwrap_or(0)
    }

    /// The steps running through the address keyed `address` at `now_ms`.
    fn running_on(&self, address: &str, now_ms: u64) -> u64 {
        self.running.get(address).map_or(0, |steps| {
            steps.values().filter(|end| **end > now_ms).count() as u64
        })
    }

    /// The site's token `take` takes at `now_ms` when one stands, as the Valkey store's
    /// `site_token_standing` reads it: of the seed's tokens on the site that last past the use
    /// and are none it avoids, the one given first (the least token of those given at once) under
    /// both limits as its own address.
    fn standing(&self, take: &TokenTake<'_>, now_ms: u64) -> Option<SiteToken> {
        let window = usage_window(now_ms);
        let mut standing: Vec<(u64, &str, String)> = self
            .tokens
            .get(take.origin)?
            .iter()
            .filter(|(address, (given, ends))| {
                address.seed() == take.seed
                    && *ends > now_ms
                    && given.saturating_add(take.window_ms) > take.needs_until_ms
                    && !take.avoid.contains(address)
            })
            .filter_map(|(address, (given, _))| {
                let key = address.to_string();
                (self.used(&key, take.origin, window) < take.limits.site
                    && self.running_on(&key, now_ms) < take.limits.running)
                    .then(|| (*given, address.token().unwrap_or_default(), key))
            })
            .collect();
        standing.sort();
        standing.first().map(|(given, token, _)| SiteToken {
            token: (*token).to_string(),
            given_at_ms: *given,
        })
    }

    fn ranked(&self) -> Vec<ProxyState> {
        let mut healthy: Vec<ProxyState> = self
            .seeds
            .values()
            .filter(|s| s.healthy)
            .cloned()
            .collect();
        // By the download, a speed not measured last, as the Valkey store ranks them.
        let speed = |s: &ProxyState| s.download_ms.unwrap_or(u64::MAX);
        healthy.sort_by(|a, b| (speed(a), &a.seed.id).cmp(&(speed(b), &b.seed.id)));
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

    /// The length of the mark that doubles on seed `id` in `set` while it is remembered.
    fn last_ms(&self, key: &(MarkSet, String), remembered: u64, now_ms: u64) -> Option<u64> {
        self.doublings
            .get(key)
            .filter(|(set_at, ms)| now_ms < set_at + ms + remembered)
            .map(|(_, ms)| *ms)
    }

    /// When the mark on `field` in `set` ends, while it is on.
    fn on_until(&self, set: &MarkSet, field: &str, now_ms: u64) -> Option<u64> {
        self.marks
            .get(set)
            .and_then(|f| f.get(field))
            .copied()
            .filter(|until| *until > now_ms)
    }

    /// Set a mark that doubles on seed `id` in `set`, by [`doubled_ms`] as the Valkey store's
    /// script does.
    fn double(
        &mut self,
        set: MarkSet,
        id: &str,
        said: Option<u64>,
        [first, most, remembered]: [u64; 3],
        now_ms: u64,
    ) -> u64 {
        if self.on_until(&set, id, now_ms).is_some() {
            return 0;
        }
        let key = (set.clone(), id.to_string());
        let ms = doubled_ms(said, self.last_ms(&key, remembered, now_ms), first, most);
        self.doublings.insert(key, (now_ms, ms));
        self.mark(set, id, now_ms + ms);
        ms
    }

    /// Forget the mark that doubles on seed `id` in `set` and its doubling, unless it outlives a
    /// step started at `started_at_ms` ([`outlives_pass`]).
    fn forget(
        &mut self,
        set: MarkSet,
        id: &str,
        remembered: u64,
        started_at_ms: u64,
        now_ms: u64,
    ) -> bool {
        let key = (set.clone(), id.to_string());
        let ends = self.on_until(&set, id, now_ms);
        if outlives_pass(ends, self.last_ms(&key, remembered, now_ms), started_at_ms) {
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

    /// The steps running through each exit's address, as the task writes keep them, in place of
    /// those held.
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

    async fn checked(
        &self,
        probed: &ProxySeed,
        check: Result<Probe, String>,
        now_ms: u64,
    ) -> Result<Option<ProxyState>, BusError> {
        self.up()?;
        let mut s = self.lock();
        let Some(stored) = s
            .seeds
            .get(&probed.id)
            .filter(|stored| stored.seed == *probed)
        else {
            return Ok(None);
        };
        let checked = stored.clone().checked(check, now_ms);
        s.seeds.insert(probed.id.clone(), checked.clone());
        s.written(&probed.id);
        Ok(Some(checked))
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
        if removed {
            s.written(id);
        }
        // Its own marks, and those of the group of its own: only those there are said.
        let own_group = GroupKey::of(id, None);
        let sets: Vec<MarkSet> = s.marks.keys().cloned().collect();
        for set in sets {
            match &set {
                MarkSet::LeftOut(_) => s.unmark(set, own_group.as_str()),
                MarkSet::Down => s.unmark(set, id),
                MarkSet::Slowed(_) | MarkSet::Refused(_) | MarkSet::HeldUp => {
                    s.doublings.remove(&(set.clone(), id.to_string()));
                    s.unmark(set, id);
                }
            }
        }
        Ok(removed)
    }

    async fn healthy(&self) -> Result<Vec<ProxyState>, BusError> {
        self.up()?;
        Ok(self.lock().ranked())
    }

    async fn record_use(
        &self,
        address: &ExitAddress,
        group: &GroupKey,
        origin: &str,
        now_ms: u64,
    ) -> Result<(), BusError> {
        self.up()?;
        let mut s = self.lock();
        let window = usage_window(now_ms);
        *s.uses
            .entry((address.to_string(), origin.to_string(), window))
            .or_default() += 1;
        if group.named() {
            *s.uses
                .entry((group.to_string(), origin.to_string(), window))
                .or_default() += 1;
        }
        s.last_used.insert(address.seed().to_string(), now_ms);
        Ok(())
    }

    async fn usage(
        &self,
        seeds: &[&ProxySeed],
        origin: &str,
        limits: Limits,
        now_ms: u64,
    ) -> Result<Vec<SeedUsage>, BusError> {
        self.up()?;
        let s = self.lock();
        let window = usage_window(now_ms);
        Ok(seeds
            .iter()
            .map(|seed| {
                let address = match seed.window_ms() {
                    Some(window_ms) => {
                        let take = TokenTake {
                            origin,
                            seed: &seed.id,
                            window_ms,
                            needs_until_ms: now_ms,
                            limits,
                            avoid: &[],
                        };
                        s.standing(&take, now_ms)
                            .map(|token| ExitAddress::through(&seed.id, &token.token))
                    }
                    None => ExitAddress::own(seed),
                };
                let key = address.map(|a| a.to_string());
                let used = key.as_deref().map_or(0, |k| s.used(k, origin, window));
                SeedUsage {
                    used,
                    group_used: match seed.group_key() {
                        group if group.named() => s.used(&group.to_string(), origin, window),
                        _ => used,
                    },
                    last_used_at_ms: s.last_used.get(&seed.id).copied(),
                    running: key.as_deref().map_or(0, |k| s.running_on(k, now_ms)),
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
        let mut s = self.lock();
        if s.rotating(id) {
            return Ok(0);
        }
        Ok(s.double(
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
        if s.rotating(id) {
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

    async fn take_token(&self, take: &TokenTake<'_>, now_ms: u64) -> Result<SiteToken, BusError> {
        self.up()?;
        let mut s = self.lock();
        if let Some(token) = s.standing(take, now_ms) {
            return Ok(token);
        }
        let fresh = SiteToken {
            token: fresh_token(),
            given_at_ms: now_ms,
        };
        s.tokens.entry(take.origin.to_string()).or_default().insert(
            ExitAddress::through(take.seed, &fresh.token),
            (now_ms, now_ms.saturating_add(take.window_ms)),
        );
        Ok(fresh)
    }

    async fn drop_token(&self, drop: &TokenDrop) -> Result<bool, BusError> {
        self.up()?;
        let now = self.clock.now_ms();
        let mut s = self.lock();
        let dropped = s
            .tokens
            .get_mut(&drop.origin)
            .and_then(|tokens| tokens.remove(&drop.address));
        Ok(dropped.is_some_and(|(_, ends)| ends > now))
    }

    async fn site_tokens(&self, origin: &str) -> Result<SiteTokens, BusError> {
        self.up()?;
        let now = self.clock.now_ms();
        Ok(SiteTokens(
            self.lock()
                .tokens
                .get(origin)
                .into_iter()
                .flatten()
                .filter(|(_, (_, ends))| *ends > now)
                .map(|(address, _)| address.clone())
                .collect(),
        ))
    }

    async fn held_up(&self, id: &str, now_ms: u64) -> Result<u64, BusError> {
        self.up()?;
        Ok(self.lock().double(
            MarkSet::HeldUp,
            id,
            None,
            [FIRST_SLOW_MS, MOST_SLOW_MS, SLOW_REMEMBERED_MS],
            now_ms,
        ))
    }

    async fn passed(&self, id: &str, origin: &str, started_at_ms: u64) -> Result<bool, BusError> {
        self.up()?;
        let now_ms = self.clock.now_ms();
        let mut s = self.lock();
        let slowing = s.forget(
            MarkSet::Slowed(origin.to_string()),
            id,
            SLOW_REMEMBERED_MS,
            started_at_ms,
            now_ms,
        );
        let refusal = s.forget(
            MarkSet::Refused(origin.to_string()),
            id,
            REFUSED_REMEMBERED_MS,
            started_at_ms,
            now_ms,
        );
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

    async fn forget_left_out(&self, group: &GroupKey, origin: &str) -> Result<bool, BusError> {
        self.up()?;
        let set = MarkSet::LeftOut(origin.to_string());
        let mut s = self.lock();
        let held = s
            .marks
            .get(&set)
            .is_some_and(|f| f.contains_key(group.as_str()));
        s.unmark(set, group.as_str());
        Ok(held)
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
                    held_up_ends_at_ms: on(&MarkSet::HeldUp, id),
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
                        MarkSet::Down | MarkSet::HeldUp => {}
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
    ) -> Result<Option<(ProxyRef, Option<u64>)>, BusError> {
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
        binding: &ProxyRef,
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
