//! In-process [`TaskStore`] with the same semantics as the Valkey one, recording every signal for
//! assertions.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use nr_shared::bus::{self, BusError, Changes};
use nr_shared::cancel::CancelSignal;
use nr_shared::learning::Counted;
use nr_shared::model::{
    ExitBinding, Failure, GroupKey, LiveState, Plan, ScrapeJob, StepId, StepRecord, TaskEnded,
    TaskId, TaskResult, TaskSpec,
};
use nr_shared::pool::{self, Claimed, ItemState, PoolItem, PoolStore, Work};
use nr_shared::proxy_pool::{ProxyStore, SITE_MAX_MS, StepMark};
use nr_shared::sessions::{PooledSession, SessionStore};
use nr_shared::tasks::{
    End, Ending, GiveUp, GiveUpParse, LiveTask, Once, ParseEnd, PickedParse, PickedStep,
    PickedTask, PlanWrite, STORE_WITHIN_MS, StepItem, StepStart, Stored, SyncDue, TaskDue,
    TaskSnapshot, TaskStore, Traces, Turn, Win, WinDone, counter, fields, follow_key, lease_end,
    picked_parse, picked_step, snapshot_of,
};

// The stand-ins beside this one: nr-shared's own tests and nr-testing both keep them at these
// paths.
use crate::learning::MemoryLearningStore;
use crate::pool::MemoryPoolStore;
use crate::proxy_pool::MemoryProxyStore;
use crate::sessions::MemorySessionStore;

/// A task's live data, as this backend keeps it.
#[derive(Debug, Default, Clone)]
pub struct MemoryTask {
    /// The request as accepted.
    pub spec: Option<TaskSpec>,
    /// The task's status.
    pub status: Option<LiveState>,
    /// The plan, as the planner's last write stored it.
    pub plan: Option<Plan>,
    /// The task's result, once it is set to end.
    pub result: Option<TaskResult>,
    /// The step that won the task.
    pub winner: Option<StepId>,
    /// Each step's record, by step.
    pub attempts: HashMap<StepId, StepRecord>,
    /// Its other fields (`fields`), by name, as the store holds them.
    pub fields: HashMap<String, String>,
}

impl MemoryTask {
    /// The task as a snapshot reads it.
    pub fn snapshot(&self) -> Option<TaskSnapshot> {
        snapshot_of(self.hash()).expect("this backend writes the fields it reads")
    }

    /// Every field of the task as the store holds it.
    fn hash(&self) -> HashMap<String, String> {
        let mut hash = self.live();
        for (step, o) in &self.attempts {
            hash.insert(fields::attempt(*step), serde_json::to_string(o).unwrap());
        }
        if let Some(status) = self.status {
            hash.insert(fields::STATUS.into(), status.as_str().to_string());
        }
        if let Some(result) = &self.result {
            hash.insert(
                fields::RESULT.into(),
                serde_json::to_string(result).unwrap(),
            );
        }
        if let Some(winner) = self.winner {
            hash.insert(fields::WINNER.into(), winner.to_string());
        }
        hash
    }

    /// What a scraper's claim reads of the task.
    fn live(&self) -> HashMap<String, String> {
        let mut live = self.fields.clone();
        if let Some(spec) = &self.spec {
            live.insert(fields::SPEC.into(), serde_json::to_string(spec).unwrap());
        }
        if let Some(plan) = &self.plan {
            live.insert(fields::PLAN.into(), serde_json::to_string(plan).unwrap());
        }
        live
    }

    /// What a parser's claim reads of the task: its spec, its plan and the parses it set.
    fn parse_live(&self) -> HashMap<String, String> {
        let mut live = self.live();
        live.retain(|name, _| {
            name == fields::SPEC || name == fields::PLAN || name.starts_with(fields::PARSE)
        });
        live
    }

    /// A counter field's value.
    fn counter(&self, field: &str) -> u64 {
        counter(self.fields.get(field).map(String::as_str)).expect("a count")
    }

    fn count(&mut self, field: &str, by: u64) {
        let now = self.counter(field) + by;
        self.fields.insert(field.to_string(), now.to_string());
    }

    /// The traffic the task's steps reported, as its field sums it.
    pub fn traffic(&self) -> u64 {
        self.counter(fields::TRAFFIC)
    }

    fn add_traffic(&mut self, bytes: u64) {
        if bytes > 0 {
            self.count(fields::TRAFFIC, bytes);
        }
    }

    /// Whether the step settled: it reported, or was given up.
    fn settled(&self, step: StepId) -> bool {
        self.attempts.contains_key(&step) || self.fields.contains_key(&fields::fail(step))
    }

    /// Each step set in the pools (`fields::ITEM`), by id, with its pool and item.
    fn items(&self) -> Vec<(StepId, String, String)> {
        let mut items: Vec<(StepId, String, String)> = self
            .fields
            .iter()
            .filter_map(|(name, value)| {
                let step = name.strip_prefix(fields::ITEM)?.parse().ok()?;
                let mut parts = value.split('\t');
                let (pool, item) = (parts.next()?, parts.next()?);
                Some((step, pool.to_string(), item.to_string()))
            })
            .collect();
        items.sort_by_key(|(step, _, _)| *step);
        items
    }

    /// The steps set in the pools that have not settled, but `but`: what the win and the task's end
    /// cancel.
    fn out(&self, but: Option<StepId>) -> Vec<(StepId, String, String)> {
        let mut out = self.items();
        out.retain(|(step, _, _)| Some(*step) != but && !self.settled(*step));
        out
    }

    /// The parses set in their pools (`fields::PARSE_ITEM`) that have no record.
    fn parses_out(&self) -> Vec<(String, StepId, String, String)> {
        let mut out: Vec<(String, StepId, String, String)> = self
            .fields
            .iter()
            .filter_map(|(name, value)| {
                let parser = name.strip_prefix(fields::PARSE_ITEM)?;
                if self.fields.contains_key(&fields::parsed(parser)) {
                    return None;
                }
                let mut parts = value.split('\t');
                let (pool, item) = (parts.next()?, parts.next()?);
                let step = parts.next()?.parse().ok()?;
                Some((parser.to_string(), step, pool.to_string(), item.to_string()))
            })
            .collect();
        out.sort();
        out
    }
}

/// Everything stored and signalled so far.
#[derive(Debug, Default, Clone)]
pub struct MemoryState {
    /// The live tasks, by id.
    pub tasks: HashMap<TaskId, MemoryTask>,
    /// The background steps' jobs, kept while their items are in their pools.
    pub background_jobs: HashMap<TaskId, ScrapeJob>,
    /// Every step cancelled (a parse by its step), in order.
    pub cancels: Vec<CancelSignal>,
    /// The timetable: each entry with when it is due.
    pub timetable: Vec<(TaskDue, u64)>,
    /// The remote sync's timetable: each stored task's entry with when it is due.
    pub sync: Vec<(SyncDue, u64)>,
    /// What each step added to the learned rows, in order.
    pub learned: Vec<Counted>,
    /// The background steps' records, in the order they reported.
    pub background: Vec<StepRecord>,
    /// Storage keys of sessions dropped from the pool.
    pub discarded_sessions: Vec<String>,
    /// Storage keys of sessions marked as having got a whole page.
    pub proven_sessions: Vec<String>,
    /// (seed, group, origin) per counted use.
    pub uses: Vec<(String, Option<String>, String)>,
    /// per remembered exit.
    pub exits: Vec<(String, String, Option<String>)>,
    /// (seed, group key, origin, mark) per mark left on a seed.
    pub marks: Vec<(String, Option<GroupKey>, String, StepMark)>,
    /// (planner instance, answer) per answer sent.
    pub answers: Vec<(String, TaskResult)>,
    /// Every task announced as ended (stored), in order.
    pub ended: Vec<TaskEnded>,
    /// The steps running through each seed.
    pub running: HashMap<String, HashMap<String, u64>>,
    /// The keys of scrapes' requests (`follow_key`), each with the open task that leads it, from
    /// the write that made it until the one that set it to end.
    pub follows: HashMap<String, TaskId>,
}

impl MemoryState {
    /// How many steps run through `seed` at `now_ms`.
    pub fn running_on(&self, seed: &str, now_ms: u64) -> u64 {
        self.running.get(seed).map_or(0, |steps| {
            steps.values().filter(|end| **end > now_ms).count() as u64
        })
    }
}

/// Count step `item` as running through `seed` until `lease_end_ms`.
fn running_add(
    running: &mut HashMap<String, HashMap<String, u64>>,
    seed: Option<&str>,
    item: &str,
    lease_end_ms: u64,
) {
    if let Some(seed) = seed.filter(|s| !s.is_empty()) {
        running
            .entry(seed.to_string())
            .or_default()
            .insert(item.to_string(), lease_end_ms);
    }
}

/// Step `item` ended: it runs through no seed (an item names one step).
fn running_remove(running: &mut HashMap<String, HashMap<String, u64>>, item: &str) {
    for steps in running.values_mut() {
        steps.remove(item);
    }
}

/// Set `due` at `at_ms` in the timetable, moving it when it is there.
fn set_due(timetable: &mut Vec<(TaskDue, u64)>, due: TaskDue, at_ms: u64) {
    timetable.retain(|(there, _)| *there != due);
    timetable.push((due, at_ms));
}

/// Changes that hear nothing, ending at `shutdown`.
fn silent<T: Send + 'static>(shutdown: CancellationToken) -> Changes<T> {
    let (hear, changes) = bus::changes();
    tokio::spawn(async move {
        shutdown.cancelled().await;
        drop(hear);
    });
    changes
}

/// The task backend in process memory, for tests.
#[derive(Debug, Default)]
pub struct MemoryTaskStore {
    state: Mutex<MemoryState>,
    pool: Arc<MemoryPoolStore>,
    traces_fail: AtomicBool,
    /// The stores its writes reach beside the task; none: it records them in its state alone.
    beside: Option<Beside>,
}

/// The stores the Valkey backend's writes of a task reach beside it, in memory.
#[derive(Debug, Clone)]
pub struct Beside {
    /// What each finished step counted.
    pub learning: Arc<MemoryLearningStore>,
    /// The seeds' uses, marks, the steps running through them and the exits kept.
    pub proxies: Arc<MemoryProxyStore>,
    /// The session pool.
    pub sessions: Arc<MemorySessionStore>,
}

impl Beside {
    /// The steps running through each seed, as `tasks` left them, where the proxy store reads them.
    fn running(&self, tasks: &MemoryTaskStore) {
        self.proxies
            .set_running(tasks.inspect(|s| s.running.clone()));
    }

    /// What a finished step leaves, written to each store as the Valkey backend's one round trip
    /// writes it.
    async fn leave(&self, t: &Traces) -> Result<(), BusError> {
        let now = t.now_ms;
        if let Some(counted) = &t.learn {
            self.learning.count(counted, now);
        }
        if let Some((id, group, site, mark)) = &t.mark {
            match *mark {
                StepMark::Slow { retry_after_ms } => {
                    self.proxies.slow(id, site, retry_after_ms, now).await?;
                }
                StepMark::Refused => {
                    self.proxies.refuse(id, site, now).await?;
                }
                StepMark::Passed { started_at_ms } => {
                    self.proxies.passed(id, site, started_at_ms).await?;
                }
                StepMark::Down => self.proxies.down(id, now).await?,
                StepMark::LeaveOutGroup => {
                    let group = group.clone().unwrap_or_else(|| GroupKey::of(id, None));
                    self.proxies.leave_out(&group, site, now).await?;
                }
            }
        }
        if let Some(exit) = &t.exit {
            let binding = ExitBinding {
                proxy: exit.proxy.clone(),
                bound_at_ms: exit.started_at_ms,
            };
            let ttl = binding.ttl_ms(now, SITE_MAX_MS);
            self.proxies
                .bind_origin(&exit.scraper, &exit.site.origin, &binding, ttl)
                .await?;
            if let Some(captured) = &exit.captured_session {
                let pooled = PooledSession::new(captured.clone(), binding);
                self.sessions.add(&exit.site.origin, &pooled, None).await?;
            }
        }
        if let Some((origin, storage_key)) = &t.prove_session {
            self.sessions.prove(origin, storage_key).await?;
        }
        Ok(())
    }
}

impl MemoryTaskStore {
    /// A backend whose items are set in `pool`.
    pub fn with_pool(pool: Arc<MemoryPoolStore>) -> Self {
        Self {
            pool,
            ..Self::default()
        }
    }

    /// A backend whose items are set in `pool`, writing beside each task what the Valkey backend
    /// writes in the same calls, to `beside`.
    pub fn writing(pool: Arc<MemoryPoolStore>, beside: Beside) -> Self {
        Self {
            pool,
            beside: Some(beside),
            ..Self::default()
        }
    }

    /// The steps running through each seed, as the task writes left them.
    fn running_beside(&self) {
        if let Some(beside) = &self.beside {
            beside.running(self);
        }
    }

    /// The pool its items are set in.
    pub fn memory_pool(&self) -> &Arc<MemoryPoolStore> {
        &self.pool
    }

    /// A task as the planner makes it, as a task of its own: spec stored,
    /// status todo, set in the task pool, its deadline in the timetable.
    /// It neither follows another nor holds the key of its request, so
    /// tests make tasks of the same request side by side; `Tasks::create`
    /// (`TaskStore::create`) is the planner's own write.
    pub fn create_now(&self, spec: TaskSpec) {
        let at_ms = spec.created_at_ms;
        self.lead(&mut self.state.lock().unwrap(), spec, at_ms);
    }

    /// Make task `spec` live in `state` as the planner's write makes it
    /// (`make_task`): the follower of the open task that holds the key of
    /// its request, if one does: its spec stored, its leader's deadline
    /// beside it, status todo, its leader named, and recorded with its
    /// leader, with neither item nor deadline. Else a task of its own
    /// ([`MemoryTaskStore::lead`]), holding that key.
    fn make(&self, state: &mut MemoryState, spec: TaskSpec, at_ms: u64) {
        let follow = follow_key(&spec);
        let open = follow
            .as_ref()
            .and_then(|key| state.follows.get(key).copied())
            .filter(|leader| {
                state
                    .tasks
                    .get(leader)
                    .is_some_and(|t| t.spec.is_some() && t.result.is_none())
            });
        if let Some(leader) = open {
            let lead = state
                .tasks
                .get_mut(&leader)
                .expect("an open leader is live");
            let deadline_at_ms = lead
                .spec
                .as_ref()
                .expect("a live task has its spec")
                .deadline_at_ms;
            lead.fields
                .insert(fields::follower(spec.id), spec.created_at_ms.to_string());
            let id = spec.id;
            let mut task = MemoryTask {
                spec: Some(spec),
                status: Some(LiveState::Todo),
                ..Default::default()
            };
            task.fields
                .insert(fields::LEADER.to_string(), leader.to_string());
            task.fields.insert(
                fields::LEADER_DEADLINE.to_string(),
                deadline_at_ms.to_string(),
            );
            state.tasks.insert(id, task);
            return;
        }
        if let Some(key) = follow {
            state.follows.insert(key, spec.id);
        }
        self.lead(state, spec, at_ms);
    }

    /// Make task `spec` live in `state` as a task of its own: spec stored,
    /// status todo, set in the task pool at `at_ms`, its deadline in the
    /// timetable.
    fn lead(&self, state: &mut MemoryState, spec: TaskSpec, at_ms: u64) {
        self.pool.offer_now(pool::TASKS, task_item(spec.id), at_ms);
        set_due(
            &mut state.timetable,
            TaskDue::Deadline { task: spec.id },
            spec.deadline_at_ms,
        );
        let id = spec.id;
        let task = MemoryTask {
            spec: Some(spec),
            status: Some(LiveState::Todo),
            ..Default::default()
        };
        state.tasks.insert(id, task);
    }

    /// Remove a task, as storing it does: its live data, its item in the task pool and its entries.
    pub fn wipe(&self, id: TaskId) {
        let mut state = self.state.lock().unwrap();
        state.tasks.remove(&id);
        self.pool.take(pool::TASKS, &id.to_string());
        state.timetable.retain(|(due, _)| due.task() != id);
    }

    /// From now on, keeping what steps leave beyond their task fails (and nothing of it is kept).
    pub fn fail_traces(&self) {
        self.traces_fail.store(true, Ordering::SeqCst);
    }

    /// What `f` reads of everything stored and signalled so far.
    pub fn inspect<R>(&self, f: impl FnOnce(&MemoryState) -> R) -> R {
        f(&self.state.lock().unwrap())
    }

    /// Run `f` on the task if it exists.
    fn task<R>(&self, id: TaskId, f: impl FnOnce(&mut MemoryTask) -> R) -> Option<R> {
        self.state.lock().unwrap().tasks.get_mut(&id).map(f)
    }

    /// Hand task `t` back at `at_ms`.
    fn hand_back(&self, t: &mut MemoryTask, id: TaskId, at_ms: u64) {
        t.count(fields::ENDS, 1);
        if t.result.is_none() {
            self.pool.offer_now(pool::TASKS, task_item(id), at_ms);
        }
    }

    /// Set task `id` in the task pool at `at_ms`, letting a planner's claim of it go first
    /// (`offer_again`).
    fn offer_again(&self, id: TaskId, at_ms: u64) {
        let item = id.to_string();
        if self.pool.state_of(pool::TASKS, &item) == ItemState::Claimed {
            self.pool.take(pool::TASKS, &item);
        }
        self.pool.offer_now(pool::TASKS, task_item(id), at_ms);
    }

    /// The counters `read` are no longer task `t`'s.
    fn refused(&self, t: &MemoryTask, id: TaskId, read: (u64, u64), at_ms: u64) -> bool {
        let (planned, ends) = read;
        if t.counter(fields::PLANNED) != planned {
            return true;
        }
        if t.counter(fields::ENDS) != ends {
            self.pool.take(pool::TASKS, &id.to_string());
            self.pool.offer_now(pool::TASKS, task_item(id), at_ms);
            return true;
        }
        false
    }

    /// Cancel task `id`'s steps `out`, take their items out of their pools and stop counting them
    /// as running (`cancel_out`).
    fn cancel_out(
        &self,
        cancels: &mut Vec<CancelSignal>,
        running: &mut HashMap<String, HashMap<String, u64>>,
        id: TaskId,
        out: Vec<(StepId, String, String)>,
    ) {
        for (step, pool, item) in out {
            cancels.push(CancelSignal {
                task_id: id,
                step_id: step,
            });
            self.pool.take(&pool, &item);
            running_remove(running, &item);
        }
    }

    /// Cancel task `id`'s parses `out`, take their items out of their pools and their leases out of
    /// the timetable (`cancel_parses`).
    fn cancel_parses(
        &self,
        cancels: &mut Vec<CancelSignal>,
        timetable: &mut Vec<(TaskDue, u64)>,
        id: TaskId,
        out: Vec<(String, StepId, String, String)>,
    ) {
        for (parser, step, pool, item) in out {
            self.pool.take(&pool, &item);
            let lease = TaskDue::ParseLease {
                task: id,
                step,
                parser,
            };
            timetable.retain(|(there, _)| *there != lease);
            cancels.push(CancelSignal {
                task_id: id,
                step_id: step,
            });
        }
    }
}

/// Task `id`'s item in the task pool.
fn task_item(id: TaskId) -> PoolItem {
    PoolItem {
        id: id.to_string(),
        tag: None,
    }
}

/// This store's own writes, each as its [`TaskStore`] method's.
impl MemoryTaskStore {
    fn planned_here(&self, id: TaskId, w: &PlanWrite<'_>) -> Once {
        let mut state = self.state.lock().unwrap();
        let MemoryState {
            tasks,
            uses,
            timetable,
            running,
            ..
        } = &mut *state;
        let Some(t) = tasks.get_mut(&id) else {
            self.pool.take(pool::TASKS, &id.to_string());
            return Once::Gone;
        };
        if t.result.is_some() {
            return Once::Before;
        }
        if self.refused(t, id, (w.read.planned, w.read.ends), w.at_ms) {
            return Once::Before;
        }
        self.pool.take(pool::TASKS, &id.to_string());
        t.plan = Some(w.plan.clone());
        t.count(fields::PLANNED, 1);
        if !w.offers.is_empty() {
            t.status = Some(LiveState::Running);
        }
        for proxy in &w.proxies {
            uses.push((
                proxy.id.clone(),
                proxy.group.clone(),
                w.plan.site.origin.clone(),
            ));
        }
        for offer in &w.offers {
            self.pool
                .offer_now(&offer.pool, offer.item.clone(), w.at_ms);
            let due = TaskDue::ScrapeLease {
                task: id,
                step: offer.step,
            };
            set_due(timetable, due, offer.lease_end_ms);
            running_add(
                running,
                offer.seed.as_deref(),
                &offer.item.id,
                offer.lease_end_ms,
            );
            t.fields.insert(
                fields::item(offer.step),
                format!(
                    "{}\t{}\t{}",
                    offer.pool,
                    offer.item.id,
                    offer.seed.as_deref().unwrap_or("")
                ),
            );
        }
        Once::Now
    }

    fn end_here(&self, end: &End<'_>) -> Ending {
        let result = end.result;
        let id = result.task_id();
        let mut state = self.state.lock().unwrap();
        let MemoryState {
            tasks,
            cancels,
            running,
            timetable,
            follows,
            ..
        } = &mut *state;
        let Some(t) = tasks.get_mut(&id) else {
            self.pool.take(pool::TASKS, &id.to_string());
            return Ending::Gone;
        };
        let ended = |t: &MemoryTask, now: bool| Ending::Ended {
            now,
            snapshot: Box::new(t.snapshot().expect("a live task has its spec")),
        };
        if t.result.is_some() {
            return ended(t, false);
        }
        if let Some(read) = end.read
            && self.refused(t, id, (read.planned, read.ends), end.now_ms)
        {
            return Ending::Refused;
        }
        t.result = Some(result.clone());
        if let Some(plan) = end.plan {
            t.plan = Some(plan.clone());
        }
        t.status = Some(LiveState::Ending);
        self.cancel_out(cancels, running, id, t.out(None));
        self.cancel_parses(cancels, timetable, id, t.parses_out());
        set_due(
            timetable,
            TaskDue::Store { task: id },
            end.now_ms + STORE_WITHIN_MS,
        );
        if let Some(key) = end.follow
            && follows.get(key) == Some(&id)
        {
            follows.remove(key);
        }
        self.pool.take(pool::TASKS, &id.to_string());
        ended(t, true)
    }

    fn won_here(&self, w: &Win<'_>) -> Result<Option<WinDone>, BusError> {
        let o = w.record;
        let id = o.task_id;
        self.pool.take(w.item.pool, w.item.id);
        let mut state = self.state.lock().unwrap();
        let MemoryState {
            tasks,
            cancels,
            running,
            timetable,
            ..
        } = &mut *state;
        let Some(t) = tasks.get_mut(&id) else {
            return Ok(None);
        };
        running_remove(running, w.item.id);
        let first = !t.attempts.contains_key(&o.step_id);
        t.attempts.entry(o.step_id).or_insert_with(|| o.clone());
        if first {
            t.add_traffic(o.traffic_bytes);
        }
        let failed = t.fields.contains_key(&fields::fail(o.step_id));
        let won = if failed || t.result.is_some() {
            false
        } else if let Some(winner) = t.winner {
            winner == o.step_id
        } else {
            t.winner = Some(o.step_id);
            self.cancel_out(cancels, running, id, t.out(Some(o.step_id)));
            for p in w.parses {
                let parser = &p.spec.parser;
                t.fields
                    .insert(fields::parse(parser), serde_json::to_string(&p.spec)?);
                t.fields.insert(
                    fields::parse_item(parser),
                    format!("{}\t{}\t{}", p.pool, p.item.id, p.spec.step_id),
                );
                self.pool.offer_now(&p.pool, p.item.clone(), w.now_ms);
                let lease = TaskDue::ParseLease {
                    task: id,
                    step: p.spec.step_id,
                    parser: parser.clone(),
                };
                set_due(timetable, lease, p.lease_end_ms);
            }
            self.hand_back(t, id, w.now_ms);
            true
        };
        Ok(Some(WinDone { first, won }))
    }

    fn failed_here(
        &self,
        o: &StepRecord,
        item: StepItem<'_>,
        failure: &Failure,
        _plan: &Plan,
        dead_session: Option<&str>,
        now_ms: u64,
    ) -> Result<Option<bool>, BusError> {
        let failure = serde_json::to_string(failure)?;
        self.pool.take(item.pool, item.id);
        let mut state = self.state.lock().unwrap();
        let Some(t) = state.tasks.get_mut(&o.task_id) else {
            return Ok(None);
        };
        let first = !t.attempts.contains_key(&o.step_id);
        t.attempts.entry(o.step_id).or_insert_with(|| o.clone());
        if let Entry::Vacant(free) = t.fields.entry(fields::fail(o.step_id)) {
            free.insert(failure);
            self.hand_back(t, o.task_id, now_ms);
        }
        if first {
            t.add_traffic(o.traffic_bytes);
        }
        running_remove(&mut state.running, item.id);
        if first
            && let Some(storage_key) = dead_session
            && !state.discarded_sessions.iter().any(|k| k == storage_key)
        {
            state.discarded_sessions.push(storage_key.to_string());
            state.proven_sessions.retain(|k| k != storage_key);
        }
        Ok(Some(first))
    }

    fn give_up_here(&self, id: TaskId, g: &GiveUp<'_>) -> Result<Option<ItemState>, BusError> {
        let mut state = self.state.lock().unwrap();
        let MemoryState {
            tasks,
            cancels,
            running,
            ..
        } = &mut *state;
        let Some(t) = tasks.get_mut(&id) else {
            return Ok(None);
        };
        if t.settled(g.step) || t.winner == Some(g.step) || t.result.is_some() {
            return Ok(None);
        }
        let at = self.pool.state_of(g.item.pool, g.item.id);
        t.fields
            .insert(fields::fail(g.step), serde_json::to_string(g.kept.at(at))?);
        self.pool.take(g.item.pool, g.item.id);
        running_remove(running, g.item.id);
        if at == ItemState::Claimed {
            cancels.push(CancelSignal {
                task_id: id,
                step_id: g.step,
            });
        }
        self.hand_back(t, id, g.now_ms);
        Ok(Some(at))
    }

    fn leave_here(&self, t: Traces) -> Result<(), BusError> {
        if self.traces_fail.load(Ordering::SeqCst) {
            return Err(BusError::Unreached("traces fail in this test".into()));
        }
        let mut state = self.state.lock().unwrap();
        if let Some(o) = t.learn {
            state.learned.push(o);
        }
        if let Some(mark) = t.mark {
            state.marks.push(mark);
        }
        if let Some(exit) = t.exit {
            state.exits.push((
                exit.proxy.id,
                exit.site.origin,
                exit.captured_session.map(|s| s.storage_key),
            ));
        }
        if let Some((_, storage_key)) = t.prove_session {
            state.proven_sessions.push(storage_key);
        }
        Ok(())
    }

    fn offer_background_here(
        &self,
        item: StepItem<'_>,
        job: &ScrapeJob,
        at_ms: u64,
        _now_ms: u64,
    ) -> bool {
        let mut state = self.state.lock().unwrap();
        let set = PoolItem {
            id: item.id.to_string(),
            tag: None,
        };
        if !self.pool.offer_now(item.pool, set, at_ms) {
            return false;
        }
        state.background_jobs.insert(job.task_id, job.clone());
        running_add(
            &mut state.running,
            job.proxy.as_ref().map(|p| p.id.as_str()),
            item.id,
            lease_end(job.deadline_at_ms),
        );
        true
    }

    fn background_reported_here(&self, record: &StepRecord, item: StepItem<'_>) {
        self.pool.take(item.pool, item.id);
        let mut state = self.state.lock().unwrap();
        state.background_jobs.remove(&record.task_id);
        running_remove(&mut state.running, item.id);
        state.background.push(record.clone());
    }

    fn remove_background_here(&self, job_id: TaskId, item: StepItem<'_>) {
        self.pool.take(item.pool, item.id);
        let mut state = self.state.lock().unwrap();
        state.background_jobs.remove(&job_id);
        running_remove(&mut state.running, item.id);
    }
}

#[async_trait]
impl TaskStore for MemoryTaskStore {
    fn pool(&self) -> Arc<dyn PoolStore> {
        self.pool.clone()
    }

    async fn create(&self, spec: &TaskSpec, now_ms: u64) -> Result<(), BusError> {
        self.make(&mut self.state.lock().unwrap(), spec.clone(), now_ms);
        Ok(())
    }

    async fn statuses(&self, ids: &[TaskId]) -> Result<Vec<Option<LiveState>>, BusError> {
        Ok(ids
            .iter()
            .map(|id| self.task(*id, |t| t.status).flatten())
            .collect())
    }

    async fn snapshot(&self, id: TaskId) -> Result<Option<TaskSnapshot>, BusError> {
        Ok(self.task(id, |t| t.snapshot()).flatten())
    }

    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError> {
        Ok(ids.iter().map(|id| self.pool.state_of(pool, id)).collect())
    }

    /// Nothing is answered: heard until `shutdown`.
    fn answers(&self, _instance: &str, shutdown: CancellationToken) -> Changes<TaskResult> {
        silent(shutdown)
    }

    async fn claim_tasks(
        &self,
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedTask>>, BusError> {
        let items = self.pool.claim_now(pool::TASKS, &[], max, now_ms);
        Ok(items
            .into_iter()
            .map(|item| {
                let work = match item.id.parse::<TaskId>() {
                    Ok(id) => Work::Read(PickedTask {
                        id,
                        task: self.task(id, |t| t.snapshot()).flatten(),
                    }),
                    Err(_) => Work::Unread(format!("{:?} is no task id", item.id)),
                };
                Claimed { id: item.id, work }
            })
            .collect())
    }

    async fn claim_steps(
        &self,
        pool: &str,
        prefer: &[String],
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedStep>>, BusError> {
        let items = self.pool.claim_now(pool, prefer, max, now_ms);
        let state = self.state.lock().unwrap();
        Ok(items
            .into_iter()
            .map(|item| {
                let named = item.id.rsplit_once(':').and_then(|(task, step)| {
                    Some((task.parse::<TaskId>().ok()?, step.parse::<StepId>().ok()?))
                });
                let work = named.map_or(Work::Gone, |(task, step)| {
                    if let Some(job) = state.background_jobs.get(&task) {
                        return Work::Read(PickedStep {
                            job: job.clone(),
                            start: StepStart {
                                background: true,
                                ..StepStart::default()
                            },
                        });
                    }
                    let live = state.tasks.get(&task).map(MemoryTask::live);
                    let canceled = state
                        .cancels
                        .iter()
                        .any(|c| c.task_id == task && c.step_id == step);
                    picked_step(&item.id, live.unwrap_or_default(), canceled)
                });
                Claimed { id: item.id, work }
            })
            .collect())
    }

    async fn claim_parses(
        &self,
        pool: &str,
        parser: &str,
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedParse>>, BusError> {
        let items = self.pool.claim_now(pool, &[], max, now_ms);
        let state = self.state.lock().unwrap();
        Ok(items
            .into_iter()
            .map(|item| {
                let named = item.id.rsplit_once(':').and_then(|(task, step)| {
                    Some((task.parse::<TaskId>().ok()?, step.parse::<StepId>().ok()?))
                });
                let work = named.map_or(Work::Gone, |(task, step)| {
                    let live = state.tasks.get(&task).map(MemoryTask::parse_live);
                    let canceled = state
                        .cancels
                        .iter()
                        .any(|c| c.task_id == task && c.step_id == step);
                    picked_parse(&item.id, parser, live.unwrap_or_default(), canceled)
                });
                Claimed { id: item.id, work }
            })
            .collect())
    }

    async fn step_start(&self, id: TaskId, step: StepId) -> Result<StepStart, BusError> {
        let state = self.state.lock().unwrap();
        let task = state.tasks.get(&id);
        Ok(StepStart {
            spec: task.and_then(|t| t.spec.clone()),
            plan: task.and_then(|t| t.plan.clone()),
            canceled: state
                .cancels
                .iter()
                .any(|c| c.task_id == id && c.step_id == step),
            background: false,
        })
    }

    async fn task(&self, id: TaskId) -> Result<Option<LiveTask>, BusError> {
        Ok(self
            .task(id, |t| {
                Some(LiveTask {
                    spec: t.spec.clone()?,
                    plan: t.plan.clone(),
                    has_result: t.result.is_some(),
                })
            })
            .flatten())
    }

    async fn turn(&self, id: TaskId, turn: &Turn<'_>) -> Result<Once, BusError> {
        let mut state = self.state.lock().unwrap();
        let Some(t) = state.tasks.get_mut(&id) else {
            self.pool.take(pool::TASKS, &id.to_string());
            return Ok(Once::Gone);
        };
        if t.result.is_some() {
            return Ok(Once::Before);
        }
        if self.refused(t, id, (turn.read.planned, turn.read.ends), turn.at_ms) {
            return Ok(Once::Before);
        }
        self.pool.take(pool::TASKS, &id.to_string());
        t.plan = Some(turn.plan.clone());
        t.fields
            .insert(fields::PARENT_STATE.to_string(), turn.state.to_string());
        t.count(fields::PLANNED, 1);
        t.status = Some(LiveState::Running);
        t.fields
            .retain(|name, _| !name.starts_with(fields::CHILD_END));
        for child in turn.children {
            self.make(&mut state, child.clone(), turn.at_ms);
        }
        if let Some(due) = turn.pace_due_at_ms {
            set_due(&mut state.timetable, TaskDue::Pace { task: id }, due);
        }
        Ok(Once::Now)
    }

    async fn planned(&self, id: TaskId, w: &PlanWrite<'_>) -> Result<Once, BusError> {
        let once = self.planned_here(id, w);
        if let Some(beside) = &self.beside {
            beside.running(self);
            if once == Once::Now {
                for proxy in &w.proxies {
                    beside
                        .proxies
                        .record_use(&proxy.id, &proxy.group_key(), &w.plan.site.origin, w.at_ms)
                        .await?;
                }
            }
        }
        Ok(once)
    }

    async fn end(&self, end: &End<'_>) -> Result<Ending, BusError> {
        let ending = self.end_here(end);
        self.running_beside();
        Ok(ending)
    }

    async fn late(&self, id: TaskId, step: StepId, at_ms: u64) -> Result<bool, BusError> {
        let mut state = self.state.lock().unwrap();
        let Some(t) = state.tasks.get_mut(&id) else {
            return Ok(false);
        };
        if t.result.is_some()
            || t.winner.is_some()
            || t.settled(step)
            || t.fields.contains_key(fields::LATE)
        {
            return Ok(false);
        }
        t.fields.insert(fields::LATE.to_string(), step.to_string());
        self.hand_back(t, id, at_ms);
        Ok(true)
    }

    async fn won(&self, w: &Win<'_>) -> Result<Option<WinDone>, BusError> {
        let done = self.won_here(w);
        self.running_beside();
        done
    }

    async fn failed(
        &self,
        o: &StepRecord,
        item: StepItem<'_>,
        failure: &Failure,
        plan: &Plan,
        dead_session: Option<&str>,
        now_ms: u64,
    ) -> Result<Option<bool>, BusError> {
        let first = self.failed_here(o, item, failure, plan, dead_session, now_ms)?;
        if let Some(beside) = &self.beside {
            beside.running(self);
            if let (Some(true), Some(storage_key)) = (first, dead_session) {
                beside
                    .sessions
                    .discard(&plan.site.origin, storage_key)
                    .await?;
            }
        }
        Ok(first)
    }

    async fn give_up(&self, id: TaskId, g: &GiveUp<'_>) -> Result<Option<ItemState>, BusError> {
        let given = self.give_up_here(id, g);
        self.running_beside();
        given
    }

    async fn parsed(&self, end: &ParseEnd<'_>) -> Result<Once, BusError> {
        let spec = end.spec;
        self.pool.take(end.item.pool, end.item.id);
        let mut state = self.state.lock().unwrap();
        let lease = TaskDue::ParseLease {
            task: spec.task_id,
            step: spec.step_id,
            parser: spec.parser.clone(),
        };
        state.timetable.retain(|(there, _)| *there != lease);
        let Some(t) = state.tasks.get_mut(&spec.task_id) else {
            return Ok(Once::Gone);
        };
        if !t.fields.contains_key(&fields::parse(&spec.parser)) {
            return Ok(Once::Before);
        }
        let Entry::Vacant(free) = t.fields.entry(fields::parsed(&spec.parser)) else {
            return Ok(Once::Before);
        };
        free.insert(serde_json::to_string(end.record)?);
        self.hand_back(t, spec.task_id, end.now_ms);
        Ok(Once::Now)
    }

    async fn give_up_parse(&self, g: &GiveUpParse<'_>) -> Result<Option<ItemState>, BusError> {
        let mut state = self.state.lock().unwrap();
        let MemoryState { tasks, cancels, .. } = &mut *state;
        let Some(t) = tasks.get_mut(&g.task) else {
            return Ok(None);
        };
        if !t.fields.contains_key(&fields::parse(g.parser))
            || t.fields.contains_key(&fields::parsed(g.parser))
            || t.result.is_some()
        {
            return Ok(None);
        }
        let at = self.pool.state_of(g.item.pool, g.item.id);
        t.fields.insert(
            fields::parsed(g.parser),
            serde_json::to_string(g.kept.at(at))?,
        );
        self.pool.take(g.item.pool, g.item.id);
        if at == ItemState::Claimed {
            cancels.push(CancelSignal {
                task_id: g.task,
                step_id: g.step,
            });
        }
        self.hand_back(t, g.task, g.now_ms);
        Ok(Some(at))
    }

    async fn deadline(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError> {
        let mut state = self.state.lock().unwrap();
        let Some(t) = state.tasks.get_mut(&id) else {
            return Ok(Once::Gone);
        };
        let Entry::Vacant(free) = t.fields.entry(fields::DEADLINE.to_string()) else {
            return Ok(Once::Before);
        };
        free.insert("1".to_string());
        t.count(fields::ENDS, 1);
        if t.result.is_none() {
            self.offer_again(id, now_ms);
        }
        Ok(Once::Now)
    }

    async fn store_due(&self, id: TaskId, now_ms: u64) -> Result<(), BusError> {
        let mut state = self.state.lock().unwrap();
        let MemoryState {
            tasks, timetable, ..
        } = &mut *state;
        let Some(t) = tasks.get_mut(&id).filter(|t| t.result.is_some()) else {
            return Ok(());
        };
        t.count(fields::ENDS, 1);
        self.offer_again(id, now_ms);
        set_due(
            timetable,
            TaskDue::Store { task: id },
            now_ms + STORE_WITHIN_MS,
        );
        Ok(())
    }

    async fn pace(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError> {
        let mut state = self.state.lock().unwrap();
        let Some(t) = state.tasks.get_mut(&id) else {
            return Ok(Once::Gone);
        };
        if t.result.is_some() {
            return Ok(Once::Before);
        }
        t.count(fields::ENDS, 1);
        self.offer_again(id, now_ms);
        Ok(Once::Now)
    }

    async fn leave(&self, t: Traces) -> Result<(), BusError> {
        self.leave_here(t.clone())?;
        if let Some(beside) = &self.beside {
            beside.leave(&t).await?;
        }
        Ok(())
    }

    fn cancels(&self, shutdown: CancellationToken) -> Changes<CancelSignal> {
        silent(shutdown)
    }

    async fn stopped(&self, running: &[CancelSignal]) -> Result<Vec<bool>, BusError> {
        let state = self.state.lock().unwrap();
        Ok(running
            .iter()
            .map(|r| {
                let named = state
                    .cancels
                    .iter()
                    .any(|c| c.task_id == r.task_id && c.step_id == r.step_id);
                let kept = state.tasks.contains_key(&r.task_id)
                    || state.background_jobs.contains_key(&r.task_id);
                named || !kept
            })
            .collect())
    }

    async fn stored(&self, s: &Stored<'_>) -> Result<(), BusError> {
        let id = s.task;
        let mut state = self.state.lock().unwrap();
        self.pool.take(pool::TASKS, &id.to_string());
        state.timetable.retain(|(due, _)| !s.dues.contains(due));
        if s.live && !state.tasks.contains_key(&id) {
            return Ok(());
        }
        if let Some((instance, answer)) = s.answer {
            state.answers.push((instance.to_string(), answer.clone()));
        }
        for result in s.followers {
            let follower = result.task_id();
            let MemoryState {
                tasks, timetable, ..
            } = &mut *state;
            if let Some(f) = tasks.get_mut(&follower)
                && f.result.is_none()
            {
                f.result = Some(result.clone());
                f.status = Some(LiveState::Ending);
                if let Some(replied) = s.replied {
                    f.fields
                        .insert(fields::REPLIED.to_string(), replied.to_string());
                }
                set_due(
                    timetable,
                    TaskDue::Store { task: follower },
                    s.at_ms + STORE_WITHIN_MS,
                );
                self.offer_again(follower, s.at_ms);
            }
        }
        state.tasks.remove(&id);
        if let Some((parent, end)) = s.child_end
            && let Some(p) = state.tasks.get_mut(&parent)
            && p.result.is_none()
        {
            p.count(fields::CHILDREN_ENDED, 1);
            let n = p.counter(fields::CHILDREN_ENDED);
            p.fields
                .insert(fields::child_end(n), serde_json::to_string(end).unwrap());
            p.add_traffic(end.traffic_bytes);
            self.hand_back(p, parent, s.at_ms);
        }
        state.sync.retain(|(there, _)| there != s.sync);
        state.sync.push((s.sync.clone(), s.at_ms));
        if let Some(ended) = s.ended {
            state.ended.push(ended.clone());
        }
        Ok(())
    }

    fn ended(&self, shutdown: CancellationToken) -> Changes<TaskEnded> {
        silent(shutdown)
    }

    async fn offer_background(
        &self,
        item: StepItem<'_>,
        job: &ScrapeJob,
        at_ms: u64,
        now_ms: u64,
    ) -> Result<bool, BusError> {
        let set = self.offer_background_here(item, job, at_ms, now_ms);
        self.running_beside();
        Ok(set)
    }

    async fn background_reported(
        &self,
        record: &StepRecord,
        item: StepItem<'_>,
    ) -> Result<(), BusError> {
        self.background_reported_here(record, item);
        self.running_beside();
        Ok(())
    }

    async fn background_result(&self, job_id: TaskId) -> Result<Option<StepRecord>, BusError> {
        Ok(self
            .state
            .lock()
            .unwrap()
            .background
            .iter()
            .rev()
            .find(|o| o.task_id == job_id)
            .cloned())
    }

    fn background_results(&self, shutdown: CancellationToken) -> Changes<TaskId> {
        silent(shutdown)
    }

    async fn remove_background(&self, job_id: TaskId, item: StepItem<'_>) -> Result<(), BusError> {
        self.remove_background_here(job_id, item);
        self.running_beside();
        Ok(())
    }
}
