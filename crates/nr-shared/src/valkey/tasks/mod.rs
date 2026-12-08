//! [`TaskStore`] on Valkey: live task data, pool items, timetable entries and task signals.

mod leave;

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use redis::{AsyncCommands, Script};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::lua;
use super::pool::{ValkeyPoolStore, claim_call};
use super::proxy_pool::{USAGE_KEPT_MS, ValkeyProxyStore, usage_counters};
use super::signals;
use crate::cancel::CancelSignal;
use crate::model::{
    Failure, LiveState, Plan, ScrapeJob, StepId, StepRecord, TaskEnded, TaskId, TaskResult,
    TaskSpec,
};
use crate::pool::{self, Claimed, ItemState, PoolStore, Work};
use crate::proxy_pool::{ExitAddress, TokenDrop};
use crate::stores::{self, BusError, Changes};
use crate::tasks::{
    ByPlace, Counters, End, Ending, GiveUp, KEPT_PAST_DEADLINE_MS, LiveTask, Once, ParseEnd,
    ParseOffer, PickedParse, PickedStep, PickedTask, PlanWrite, STORE_WITHIN_MS, StepItem,
    StepStart, Stored, TaskDue, TaskSnapshot, TaskStore, Traces, Turn, Win, WinDone, fields, json,
    lease_end, picked_parse, picked_step, snapshot_of, status_of,
};
/// How long (ms) a cancel marker is kept once a step in it was cancelled.
const MARKER_KEPT_MS: u64 = 900_000;
/// A background step's job is kept this long (ms) for its claim, and its result, collected when it
/// is announced, for a collector that was not listening then.
const BACKGROUND_KEPT_MS: u64 = 3_600_000;

/// A script of a task's write: the Lua every task script shares, then `own`.
fn task_script(own: &str) -> Script {
    lua::script(&[
        lua::POOL_ITEMS,
        lua::SCHED_ADD,
        lua::EXIT_ADDRESS,
        lua::ADDRESS_RUNNING,
        lua::TASK_COMMON,
        own,
    ])
}

/// A step's report's script: a task's, with the session pool's Lua, since the report's write drops
/// the session the step left dead.
fn report_script(own: &str) -> Script {
    lua::script(&[
        lua::POOL_ITEMS,
        lua::SCHED_ADD,
        lua::EXIT_ADDRESS,
        lua::ADDRESS_RUNNING,
        lua::SESSION_COMMON,
        lua::TASK_COMMON,
        own,
    ])
}

/// A claim's script: the pool's Lua, the claimer's `read`, then the claim.
fn claim_script(read: &str) -> Script {
    lua::script(&[lua::POOL_ITEMS, read, lua::POOL_CLAIM])
}

/// A background step's script: the pool's Lua and the addresses', then `own`.
fn background_script(own: &str) -> Script {
    lua::script(&[
        lua::POOL_ITEMS,
        lua::EXIT_ADDRESS,
        lua::ADDRESS_RUNNING,
        own,
    ])
}

static CREATE: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_create.lua")));
static TURN: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_turn.lua")));
static CLAIM_TASKS: LazyLock<Script> =
    LazyLock::new(|| claim_script(include_str!("../scripts/task_claim.lua")));
static CLAIM_STEPS: LazyLock<Script> =
    LazyLock::new(|| claim_script(include_str!("../scripts/step_claim.lua")));
static CLAIM_PARSES: LazyLock<Script> =
    LazyLock::new(|| claim_script(include_str!("../scripts/parse_claim.lua")));
static PLANNED_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_planned.lua")));
static RELEASE: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_release.lua")));
static END: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_end.lua")));
static LATE: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_late.lua")));
static WIN: LazyLock<Script> =
    LazyLock::new(|| report_script(include_str!("../scripts/task_win.lua")));
static FAIL: LazyLock<Script> =
    LazyLock::new(|| report_script(include_str!("../scripts/task_fail.lua")));
static GIVE_UP_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_give_up.lua")));
static PARSED: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_parsed.lua")));
static DEADLINE: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_deadline.lua")));
static STORE_DUE: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_store_due.lua")));
static PACE: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_pace.lua")));
static STORED: LazyLock<Script> =
    LazyLock::new(|| task_script(include_str!("../scripts/task_stored.lua")));
static BACKGROUND_OFFER: LazyLock<Script> =
    LazyLock::new(|| background_script(include_str!("../scripts/background_offer.lua")));
static BACKGROUND_REPORT: LazyLock<Script> = LazyLock::new(|| {
    lua::script(&[
        lua::POOL_ITEMS,
        lua::EXIT_ADDRESS,
        lua::ADDRESS_RUNNING,
        lua::SITE_TOKEN,
        include_str!("../scripts/background_report.lua"),
    ])
});
static BACKGROUND_REMOVE: LazyLock<Script> =
    LazyLock::new(|| background_script(include_str!("../scripts/background_remove.lua")));

/// Tasks on Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyTaskStore {
    kv: Kv,
    pools: ValkeyPoolStore,
    /// What the traces a step leaves read of a seed, rarely.
    proxies: ValkeyProxyStore,
}

impl ValkeyTaskStore {
    /// Tasks on the connection `kv`, with the pools and the proxy seeds on it too.
    pub fn new(kv: Kv) -> Self {
        Self {
            pools: ValkeyPoolStore::new(kv.clone()),
            proxies: ValkeyProxyStore::new(kv.clone()),
            kv,
        }
    }
}

/// Task `id` handed back at `at_ms`, as `hand_back` takes it: the task pool and the task's item
/// there.
fn hand_lua(id: TaskId, at_ms: u64) -> serde_json::Value {
    json!({
        "pool": pool::TASKS,
        "id": id.to_string(),
        "at": at_ms.to_string(),
    })
}

/// A piece of task `id`'s work given up at `now_ms`, as `give_up` takes it.
fn give_up_lua<T: serde::Serialize>(
    id: TaskId,
    step: StepId,
    item: StepItem<'_>,
    kept: &str,
    by_place: &ByPlace<T>,
    now_ms: u64,
) -> Result<serde_json::Value, BusError> {
    let item = item_lua(item);
    Ok(json!({
        "pool": item["pool"],
        "item": item["item"],
        "step": step,
        "kept": kept,
        "open": serde_json::to_string(&by_place.open)?,
        "claimed": serde_json::to_string(&by_place.claimed)?,
        "absent": serde_json::to_string(&by_place.absent)?,
        "ttl_ms": MARKER_KEPT_MS,
        "task_id": id,
        "hand": hand_lua(id, now_ms),
    }))
}

/// How long task `spec`'s live data is kept, made at `now_ms` (ms).
fn kept_ms(spec: &TaskSpec, now_ms: u64) -> u64 {
    spec.deadline_at_ms
        .saturating_add(KEPT_PAST_DEADLINE_MS)
        .saturating_sub(now_ms)
}

/// Task `spec` made live at `at_ms`, as `make_task` takes it.
fn make_lua(spec: &TaskSpec, at_ms: u64) -> serde_json::Value {
    json!({
        "pool": pool::TASKS,
        "id": spec.id.to_string(),
        "at": at_ms.to_string(),
        "deadline": spec.deadline_at_ms.to_string(),
        "entry": TaskDue::Deadline { task: spec.id }.member(),
    })
}

/// The parses of task `id` to set (a win's, a parse task's as it is made), as `set_parse` takes
/// each: its parser, its spec, its pool and item, and its step.
fn parses_lua(parses: &[ParseOffer]) -> Result<Vec<serde_json::Value>, BusError> {
    let mut out = Vec::with_capacity(parses.len());
    for p in parses {
        out.push(json!({
            "parser": p.spec.parser,
            "spec": serde_json::to_string(&p.spec)?,
            "pool": p.pool,
            "id": p.item.id,
            "step": p.spec.step_id,
        }));
    }
    Ok(out)
}

/// A crawl's or a map's turn, as `scripts/task_turn.lua` takes it.
fn turn_lua(id: TaskId, t: &Turn<'_>) -> Result<serde_json::Value, BusError> {
    let mut children = Vec::with_capacity(t.children.len());
    for child in t.children {
        children.push(json!({
            "key": keys::task(child.id),
            "spec": serde_json::to_string(child)?,
            "kept_ms": kept_ms(child, t.at_ms).to_string(),
            "make": make_lua(child, t.at_ms),
        }));
    }
    let mut turn = json!({
        "pool": pool::TASKS,
        "id": id.to_string(),
        "read": {"planned": t.read.planned, "ends": t.read.ends},
        "heard": t.heard,
        "at": t.at_ms.to_string(),
        "children": children,
    });
    // Left out, not null, for a turn that sets no pace: Lua reads a JSON null as a value that
    // holds.
    if let Some(due) = t.pace_due_at_ms {
        turn["pace"] = json!({
            "due": due.to_string(),
            "entry": TaskDue::Pace { task: id }.member(),
        });
    }
    Ok(turn)
}

/// The store of task `id` due [`STORE_WITHIN_MS`] after `now_ms`, with its entry in the timetable.
fn store_lua(id: TaskId, now_ms: u64) -> serde_json::Value {
    json!({
        "due": now_ms.saturating_add(STORE_WITHIN_MS).to_string(),
        "entry": TaskDue::Store { task: id }.member(),
    })
}

/// A flat list of fields and values (an `HGETALL` read in a script).
fn pairs(flat: Vec<String>) -> HashMap<String, String> {
    let mut flat = flat.into_iter();
    let mut out = HashMap::new();
    while let (Some(field), Some(value)) = (flat.next(), flat.next()) {
        out.insert(field, value);
    }
    out
}

/// The task whole as a script read it (`HGETALL`), `None` once it is gone.
fn snapshot_read(id: TaskId, flat: Vec<String>) -> Result<Option<TaskSnapshot>, BusError> {
    snapshot_of(pairs(flat)).map_err(|err| BusError::Decode {
        key: keys::task(id),
        what: "a field does not read".into(),
        source: Some(err.into()),
    })
}

/// A step's or a parse's item, as the scripts take it.
fn item_lua(item: StepItem<'_>) -> serde_json::Value {
    json!({"pool": item.pool, "item": item.id})
}

/// The planner's write of the plan, as `scripts/task_planned.lua` takes it.
fn plan_write_lua(id: TaskId, w: &PlanWrite<'_>) -> serde_json::Value {
    let mut counters = Vec::new();
    for proxy in &w.proxies {
        counters.extend(usage_counters(
            &ExitAddress::of(proxy),
            &proxy.group_key(),
            &w.plan.site.origin,
            w.at_ms,
        ));
    }
    let steps: Vec<serde_json::Value> = w
        .offers
        .iter()
        .map(|it| {
            let due = TaskDue::ScrapeLease {
                task: id,
                step: it.step,
            };
            json!({
                "step": it.step.to_string(),
                "pool": it.pool,
                "id": it.item.id,
                "tag": it.item.tag.as_deref().unwrap_or(""),
                "lease_end": it.lease_end_ms.to_string(),
                "entry": due.member(),
                "address": it.address.as_ref().map_or_default(ToString::to_string),
            })
        })
        .collect();
    json!({
        "pool": pool::TASKS,
        "id": id.to_string(),
        "read": {"planned": w.read.planned, "ends": w.read.ends},
        "at": w.at_ms.to_string(),
        "counters": counters,
        "counted_for_ms": USAGE_KEPT_MS,
        "seeds": w.proxies.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(),
        "steps": steps,
    })
}

#[async_trait]
impl TaskStore for ValkeyTaskStore {
    fn pool(&self) -> Arc<dyn PoolStore> {
        Arc::new(self.pools.clone())
    }

    async fn create(
        &self,
        spec: &TaskSpec,
        parses: &[ParseOffer],
        now_ms: u64,
    ) -> Result<(), BusError> {
        let cfg = json!({
            "spec": serde_json::to_string(spec)?,
            "kept_ms": kept_ms(spec, now_ms).to_string(),
            "make": make_lua(spec, now_ms),
            "parses": parses_lua(parses)?,
        });
        let _: i64 = lua::call(&CREATE, &[keys::task(spec.id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn statuses(&self, ids: &[TaskId]) -> Result<Vec<Option<LiveState>>, BusError> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut pipe = redis::pipe();
        for id in ids {
            pipe.hget(keys::task(*id), fields::STATUS);
        }
        let raw: Vec<Option<String>> = pipe.query_async(&mut self.kv.conn()).await?;
        ids.iter()
            .zip(raw)
            .map(|(id, raw)| {
                raw.as_deref()
                    .map(status_of)
                    .transpose()
                    .map_err(|err| BusError::Decode {
                        key: keys::task(*id),
                        what: "a field does not read".into(),
                        source: Some(err.into()),
                    })
            })
            .collect()
    }

    async fn snapshot(&self, id: TaskId) -> Result<Option<TaskSnapshot>, BusError> {
        let fields: HashMap<String, String> = self.kv.conn().hgetall(keys::task(id)).await?;
        snapshot_of(fields).map_err(|err| BusError::Decode {
            key: keys::task(id),
            what: "a field does not read".into(),
            source: Some(err.into()),
        })
    }

    async fn states(&self, pool: &str, ids: &[String]) -> Result<Vec<ItemState>, BusError> {
        self.pools.states(pool, ids).await
    }

    fn answers(&self, instance: &str, shutdown: CancellationToken) -> Changes<TaskResult> {
        let (hear, answers) = stores::changes();
        // One that does not read is missed.
        let read = |payload: &str| {
            serde_json::from_str(payload)
                .map(|result| vec![result])
                .map_err(|err| err.to_string())
        };
        signals::hear(&self.kv, &keys::ch_done(instance), shutdown, read, hear);
        answers
    }

    async fn claim_tasks(
        &self,
        max: usize,
        now_ms: u64,
    ) -> Result<Vec<Claimed<PickedTask>>, BusError> {
        if max == 0 {
            return Ok(Vec::new());
        }
        let read: Vec<(String, Vec<String>)> =
            claim_call(&CLAIM_TASKS, pool::TASKS, &[], max, now_ms)
                .invoke_async(&mut self.kv.conn())
                .await?;
        Ok(read
            .into_iter()
            .map(|(item, flat)| {
                let work = match item.parse::<TaskId>() {
                    Ok(id) => match snapshot_of(pairs(flat)) {
                        Ok(task) => Work::Read(PickedTask { id, task }),
                        Err(why) => Work::Unread(crate::error::chain(&why).to_string()),
                    },
                    Err(_) => Work::Unread(format!("{item:?} is no task id")),
                };
                Claimed { id: item, work }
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
        type Read = (String, Option<String>, Vec<String>, i64);

        if max == 0 {
            return Ok(Vec::new());
        }
        let read: Vec<Read> = claim_call(&CLAIM_STEPS, pool, prefer, max, now_ms)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(read
            .into_iter()
            .map(|(id, background, task, canceled)| {
                let work = match background {
                    Some(job) => match serde_json::from_str::<ScrapeJob>(&job) {
                        Ok(job) => Work::Read(PickedStep {
                            job,
                            start: StepStart {
                                background: true,
                                ..StepStart::default()
                            },
                        }),
                        Err(err) => Work::Unread(format!("background job: {err}")),
                    },
                    None => picked_step(&id, pairs(task), canceled == 1),
                };
                Claimed { id, work }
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
        if max == 0 {
            return Ok(Vec::new());
        }
        let read: Vec<(String, Vec<String>, i64)> =
            claim_call(&CLAIM_PARSES, pool, &[], max, now_ms)
                .invoke_async(&mut self.kv.conn())
                .await?;
        Ok(read
            .into_iter()
            .map(|(id, task, canceled)| Claimed {
                work: picked_parse(&id, parser, pairs(task), canceled == 1),
                id,
            })
            .collect())
    }

    async fn step_start(&self, id: TaskId, step: StepId) -> Result<StepStart, BusError> {
        let ((spec, plan), canceled): ((Option<String>, Option<String>), bool) = redis::pipe()
            .cmd("HMGET")
            .arg(keys::task(id))
            .arg(&[fields::SPEC, fields::PLAN])
            .sismember(keys::task_cancel(id), step.to_string())
            .query_async(&mut self.kv.conn())
            .await?;
        Ok(StepStart {
            spec: json(spec)?,
            plan: json(plan)?,
            canceled,
            background: false,
        })
    }

    async fn task(&self, id: TaskId) -> Result<Option<LiveTask>, BusError> {
        let (spec, plan, result): (Option<String>, Option<String>, Option<String>) =
            redis::cmd("HMGET")
                .arg(keys::task(id))
                .arg(&[fields::SPEC, fields::PLAN, fields::RESULT])
                .query_async(&mut self.kv.conn())
                .await?;
        let Some(spec) = json(spec)? else {
            return Ok(None);
        };
        Ok(Some(LiveTask {
            spec,
            plan: json(plan)?,
            has_result: result.is_some(),
        }))
    }

    async fn turn(&self, id: TaskId, turn: &Turn<'_>) -> Result<Once, BusError> {
        let mut cfg = turn_lua(id, turn)?;
        cfg["plan"] = serde_json::to_string(turn.plan)?.into();
        cfg["state"] = turn.state.into();
        let set: i64 = lua::call(&TURN, &[keys::task(id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(once(set))
    }

    async fn planned(&self, id: TaskId, write: &PlanWrite<'_>) -> Result<Once, BusError> {
        let mut cfg = plan_write_lua(id, write);
        cfg["plan"] = serde_json::to_string(write.plan)?.into();
        let set: i64 = lua::call(&PLANNED_SCRIPT, &[keys::task(id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(once(set))
    }

    async fn release(&self, id: TaskId, read: Counters, at_ms: u64) -> Result<Once, BusError> {
        let cfg = json!({
            "pool": pool::TASKS,
            "id": id.to_string(),
            "read": {"planned": read.planned, "ends": read.ends},
            "at": at_ms.to_string(),
        });
        let released: i64 = lua::call(&RELEASE, &[keys::task(id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(once(released))
    }

    async fn end(&self, end: &End<'_>) -> Result<Ending, BusError> {
        let result = end.result;
        let id = result.task_id();
        let mut cfg = json!({
            "ttl_ms": MARKER_KEPT_MS,
            "task_id": id,
            "pool": pool::TASKS,
            "id": id.to_string(),
            "at": end.now_ms.to_string(),
            "store": store_lua(id, end.now_ms),
        });
        // Left out, not null, for a write made whatever was read: Lua reads a JSON null as a value
        // that holds. A parent's close heeds only its plan's writes, as its turn does: no `ends`.
        if let Some(read) = end.read {
            cfg["read"] = match end.plan {
                Some(_) => json!({"planned": read.planned}),
                None => json!({"planned": read.planned, "ends": read.ends}),
            };
        }
        if let Some(plan) = end.plan {
            cfg["plan"] = serde_json::to_string(plan)?.into();
        }
        cfg["result"] = serde_json::to_string(result)?.into();
        let (code, flat): (i64, Vec<String>) =
            lua::call(&END, &[keys::task(id), keys::task_cancel(id)], &cfg)
                .invoke_async(&mut self.kv.conn())
                .await?;
        Ok(match code {
            -1 => Ending::Gone,
            -2 => Ending::Refused,
            code => match snapshot_read(id, flat)? {
                Some(snapshot) => Ending::Ended {
                    now: code == 1,
                    snapshot: Box::new(snapshot),
                },
                None => Ending::Gone,
            },
        })
    }

    async fn late(&self, id: TaskId, step: StepId, at_ms: u64) -> Result<bool, BusError> {
        let cfg = json!({
            "step": step.to_string(),
            "hand": hand_lua(id, at_ms),
        });
        let told: i64 = lua::call(&LATE, &[keys::task(id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(told == 1)
    }

    async fn won(&self, w: &Win<'_>) -> Result<Option<WinDone>, BusError> {
        let o = w.record;
        let parses = parses_lua(w.parses)?;
        let item = item_lua(w.item);
        let cfg = json!({
            "step": o.step_id.to_string(),
            "record": serde_json::to_string(o)?,
            "task_id": o.task_id,
            "pool": item["pool"],
            "item": item["item"],
            "ttl_ms": MARKER_KEPT_MS,
            "attempt": fields::attempt(o.step_id),
            "failed": fields::fail(o.step_id),
            "traffic": o.traffic_bytes,
            "hand": hand_lua(o.task_id, w.now_ms),
            "parses": parses,
            "dead": w.dead_session.unwrap_or(""),
        });
        let mut task_keys = vec![keys::task(o.task_id), keys::task_cancel(o.task_id)];
        if w.dead_session.is_some() {
            task_keys.push(keys::sessions(&o.site.origin));
        }
        let reply: Option<(u8, u8)> = lua::call(&WIN, &task_keys, &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(reply.map(|(first, won)| WinDone {
            first: first == 1,
            won: won == 1,
        }))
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
        let mut task_keys = vec![keys::task(o.task_id)];
        if dead_session.is_some() {
            task_keys.push(keys::sessions(&plan.site.origin));
        }
        let mut it = item_lua(item);
        it["traffic"] = o.traffic_bytes.into();
        it["step"] = o.step_id.to_string().into();
        it["hand"] = hand_lua(o.task_id, now_ms);
        it["attempt"] = fields::attempt(o.step_id).into();
        it["record"] = serde_json::to_string(o)?.into();
        it["failed"] = fields::fail(o.step_id).into();
        it["failure"] = serde_json::to_string(failure)?.into();
        it["dead"] = dead_session.unwrap_or("").into();
        let first: Option<i64> = lua::call(&FAIL, &task_keys, &it)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(first.map(|first| first == 1))
    }

    async fn give_up(&self, id: TaskId, g: &GiveUp<'_>) -> Result<Option<ItemState>, BusError> {
        let mut cfg = give_up_lua(id, g.step, g.item, &fields::fail(g.step), &g.kept, g.now_ms)?;
        cfg["attempt"] = fields::attempt(g.step).into();
        let state: String = lua::call(
            &GIVE_UP_SCRIPT,
            &[keys::task(id), keys::task_cancel(id)],
            &cfg,
        )
        .invoke_async(&mut self.kv.conn())
        .await?;
        Ok(item_state(&state))
    }

    async fn parsed(&self, end: &ParseEnd<'_>) -> Result<Once, BusError> {
        let spec = end.spec;
        let item = item_lua(end.item);
        let cfg = json!({
            "record": serde_json::to_string(end.record)?,
            "pool": item["pool"],
            "item": item["item"],
            "spec_field": fields::parse(&spec.parser),
            "record_field": fields::parsed(&spec.parser),
            "hand": hand_lua(spec.task_id, end.now_ms),
        });
        let kept: i64 = lua::call(&PARSED, &[keys::task(spec.task_id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(once(kept))
    }

    async fn deadline(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError> {
        let cfg = json!({"hand": hand_lua(id, now_ms)});
        let marked: i64 = lua::call(&DEADLINE, &[keys::task(id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(once(marked))
    }

    async fn store_due(&self, id: TaskId, now_ms: u64) -> Result<(), BusError> {
        let cfg = json!({
            "hand": hand_lua(id, now_ms),
            "store": store_lua(id, now_ms),
        });
        let _: i64 = lua::call(&STORE_DUE, &[keys::task(id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn pace(&self, id: TaskId, now_ms: u64) -> Result<Once, BusError> {
        let cfg = json!({"hand": hand_lua(id, now_ms)});
        let handed: i64 = lua::call(&PACE, &[keys::task(id)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(once(handed))
    }

    async fn leave(&self, traces: Traces) -> Result<(), BusError> {
        leave::leave(&self.kv, &self.proxies, traces).await
    }

    fn cancels(&self, shutdown: CancellationToken) -> Changes<CancelSignal> {
        let (hear, cancels) = stores::changes();
        let read = |payload: &str| {
            serde_json::from_str(payload)
                .map(|signal| vec![signal])
                .map_err(|err| err.to_string())
        };
        signals::hear(&self.kv, keys::CH_CANCEL, shutdown, read, hear);
        cancels
    }

    async fn stopped(&self, running: &[CancelSignal]) -> Result<Vec<bool>, BusError> {
        if running.is_empty() {
            return Ok(Vec::new());
        }
        let mut pipe = redis::pipe();
        for signal in running {
            pipe.sismember(
                keys::task_cancel(signal.task_id),
                signal.step_id.to_string(),
            )
            .exists(keys::task(signal.task_id))
            .exists(keys::background_job(signal.task_id));
        }
        let read: Vec<bool> = pipe.query_async(&mut self.kv.conn()).await?;
        Ok(read
            .chunks(3)
            .map(|read| match read {
                [named, task, job] => *named || !(*task || *job),
                _ => false,
            })
            .collect())
    }

    async fn stored(&self, s: &Stored<'_>) -> Result<(), BusError> {
        let id = s.task;
        let mut it = json!({
            "pool": pool::TASKS,
            "id": id.to_string(),
            "live": s.live,
            "at": s.at_ms.to_string(),
            "sync": {
                "due": s.at_ms.to_string(),
                "entry": s.sync.member(),
            },
            "dues": s.dues.iter().map(TaskDue::member).collect::<Vec<_>>(),
        });
        // Each left out, not null, for a task that is none of them.
        if let Some((instance, result)) = s.answer {
            it["answer"] = json!({"to": instance, "result": serde_json::to_string(result)?});
        }
        if let Some(ended) = s.ended {
            it["ended"] = serde_json::to_string(ended)?.into();
        }
        if let Some((parent, end)) = s.child_end {
            it["child_end"] = json!({
                "parent": parent.to_string(),
                "end": serde_json::to_string(end)?,
                "traffic": end.traffic_bytes.to_string(),
            });
        }
        let mut task_keys = vec![keys::task(id), keys::task_cancel(id)];
        if let Some((parent, _)) = s.child_end {
            task_keys.push(keys::task(parent));
        }
        let _: i64 = lua::call(&STORED, &task_keys, &it)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    fn ended(&self, shutdown: CancellationToken) -> Changes<TaskEnded> {
        let (hear, ended) = stores::changes();
        let read = |payload: &str| {
            serde_json::from_str(payload)
                .map(|ended| vec![ended])
                .map_err(|err| err.to_string())
        };
        signals::hear(&self.kv, keys::CH_TASK_ENDED, shutdown, read, hear);
        ended
    }

    async fn offer_background(
        &self,
        item: StepItem<'_>,
        job: &ScrapeJob,
        at_ms: u64,
        now_ms: u64,
    ) -> Result<bool, BusError> {
        let mut cfg = item_lua(item);
        cfg["at"] = at_ms.to_string().into();
        cfg["address"] = job
            .proxy
            .as_ref()
            .map_or_default(|p| ExitAddress::of(p).to_string())
            .into();
        cfg["lease_end"] = lease_end(job.deadline_at_ms).to_string().into();
        cfg["now"] = now_ms.to_string().into();
        cfg["job"] = serde_json::to_string(job)?.into();
        cfg["kept_ms"] = BACKGROUND_KEPT_MS.into();
        let set: i64 = lua::call(
            &BACKGROUND_OFFER,
            &[keys::background_job(job.task_id)],
            &cfg,
        )
        .invoke_async(&mut self.kv.conn())
        .await?;
        Ok(set == 1)
    }

    async fn background_reported(
        &self,
        record: &StepRecord,
        item: StepItem<'_>,
        drop: Option<&TokenDrop>,
    ) -> Result<(), BusError> {
        let mut cfg = item_lua(item);
        cfg["record"] = serde_json::to_string(record)?.into();
        cfg["kept_ms"] = BACKGROUND_KEPT_MS.into();
        cfg["job_id"] = record.task_id.to_string().into();
        let mut job_keys = vec![
            keys::background_result(record.task_id),
            keys::background_job(record.task_id),
        ];
        if let Some(drop) = drop {
            job_keys.push(keys::site_tokens(&drop.origin));
            cfg["drop"] = drop.address.to_string().into();
        }
        let _: i64 = lua::call(&BACKGROUND_REPORT, &job_keys, &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn background_result(&self, job_id: TaskId) -> Result<Option<StepRecord>, BusError> {
        let key = keys::background_result(job_id);
        let raw: Option<String> = self.kv.conn().get(&key).await?;
        raw.map(|raw| serde_json::from_str(&raw))
            .transpose()
            .map_err(|err| BusError::Decode {
                key,
                what: "not a step's record".into(),
                source: Some(err.into()),
            })
    }

    fn background_results(&self, shutdown: CancellationToken) -> Changes<TaskId> {
        let (hear, results) = stores::changes();
        let read = |payload: &str| {
            payload
                .parse::<TaskId>()
                .map(|job_id| vec![job_id])
                .map_err(|err| format!("{payload:?} names no job: {err}"))
        };
        signals::hear(&self.kv, keys::CH_BACKGROUND_RESULTS, shutdown, read, hear);
        results
    }

    async fn remove_background(&self, job_id: TaskId, item: StepItem<'_>) -> Result<(), BusError> {
        let _: i64 = lua::call(
            &BACKGROUND_REMOVE,
            &[keys::background_job(job_id)],
            &item_lua(item),
        )
        .invoke_async(&mut self.kv.conn())
        .await?;
        Ok(())
    }
}

/// A set-once script's reply.
fn once(set: i64) -> Once {
    match set {
        1 => Once::Now,
        0 => Once::Before,
        _ => Once::Gone,
    }
}

/// Where a give-up script found the item it gave up ('': it gave up none).
fn item_state(state: &str) -> Option<ItemState> {
    match state {
        "open" => Some(ItemState::Open),
        "claimed" => Some(ItemState::Claimed),
        "absent" => Some(ItemState::Absent),
        _ => None,
    }
}

#[cfg(test)]
#[path = "../../../tests/live/valkey/tasks/mod.rs"]
mod live;
