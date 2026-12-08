//! [`ProxyStore`] on Valkey.

use std::collections::HashMap;
use std::sync::LazyLock;

use async_trait::async_trait;
use redis::{AsyncCommands, Cmd, Script, ScriptInvocation};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::lua;
use super::signals::{self, fields};
use crate::model::{GroupKey, ProxyKind, ProxyRef, ProxySeed, ScraperKind, SiteToken};
use crate::proxy_pool::{
    DOWN_MS, ExitAddress, ExitBound, FIRST_REFUSED_MS, FIRST_SLOW_MS, LEFT_OUT_MS, Limits,
    MOST_REFUSED_MS, MOST_SLOW_MS, MarkChange, MarkSet, Probe, ProxyState, ProxyStore,
    REFUSED_REMEMBERED_MS, SLOW_REMEMBERED_MS, SeedMarks, SeedUsage, SeedWritten, SiteMark,
    SiteTokens, TokenDrop, TokenTake, USAGE_WINDOW_MS, fresh_token, ranked_speed, usage_window,
};
use crate::stores::{BusError, Hear};

static HEALTHY_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_healthy.lua")]));
static LOAD_ONCE_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_load_once.lua")]));
pub(crate) static DOUBLING_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_mark_doubling.lua")]));
pub(crate) static FORGET_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_marks_forget.lua")]));
pub(crate) static LEFT_OUT_FORGET_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_left_out_forget.lua")]));
static WRITE_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_write.lua")]));
static DELETE_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_delete.lua")]));
static USAGE_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| site_token_script(include_str!("scripts/proxy_usage.lua")));
static TOKEN_TAKE_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| site_token_script(include_str!("scripts/site_token_take.lua")));
pub(crate) static TOKEN_DROP_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| site_token_script(include_str!("scripts/site_token_drop.lua")));

/// A script that reads or writes the site's tokens: the Lua they share, then `own`.
fn site_token_script(own: &str) -> Script {
    lua::script(&[
        lua::EXIT_ADDRESS,
        lua::ADDRESS_RUNNING,
        lua::SITE_TOKEN,
        own,
    ])
}

/// The proxy pool's state in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeyProxyStore {
    kv: Kv,
}

impl ValkeyProxyStore {
    /// The proxy pool's state on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }

    /// Write `state` in one step with its ranking and what its followers hear; when it was made from
    /// the state read as `was`, only while the seed is stored so. Whether it was written.
    async fn write(&self, state: &ProxyState, was: Option<&str>) -> Result<bool, BusError> {
        let keys = [keys::PROXY_SEEDS.to_string(), keys::PROXY_RANK.to_string()];
        let mut cfg = json!({
            "id": state.seed.id,
            "state": serde_json::to_string(state)?,
            "speed": ranked_speed(state).map_or_else(String::new, |speed| speed.to_string()),
        });
        if let Some(was) = was {
            cfg["was"] = was.into();
        }
        let written: u8 = lua::call(&WRITE_SCRIPT, &keys, &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(written == 1)
    }

    /// The sites with a mark that has not ended by `now_ms`; those ended are dropped.
    async fn marked_origins(&self, now_ms: u64) -> Result<Vec<String>, BusError> {
        let (origins,): (Vec<String>,) = redis::pipe()
            .zrembyscore(keys::PROXY_MARKED_ORIGINS, "-inf", now_ms)
            .ignore()
            .zrangebyscore(keys::PROXY_MARKED_ORIGINS, format!("({now_ms}"), "+inf")
            .query_async(&mut self.kv.conn())
            .await?;
        Ok(origins)
    }
}

#[async_trait]
impl ProxyStore for ValkeyProxyStore {
    async fn get(&self, id: &str) -> Result<Option<ProxyState>, BusError> {
        let mut conn = self.kv.conn();
        let raw: Option<String> = conn.hget(keys::PROXY_SEEDS, id).await?;
        raw.map(|json| state_of(&json, id)).transpose()
    }

    async fn list(&self) -> Result<Vec<ProxyState>, BusError> {
        let mut conn = self.kv.conn();
        let raw: HashMap<String, String> = conn.hgetall(keys::PROXY_SEEDS).await?;
        let mut states = raw
            .iter()
            .map(|(id, json)| state_of(json, id))
            .collect::<Result<Vec<_>, _>>()?;
        states.sort_by(|a, b| a.seed.id.cmp(&b.seed.id));
        Ok(states)
    }

    async fn put(&self, state: &ProxyState) -> Result<(), BusError> {
        self.write(state, None).await?;
        Ok(())
    }

    /// The state is read, the check folded into it here, and written only while the seed is
    /// stored as read.
    async fn checked(
        &self,
        probed: &ProxySeed,
        check: Result<Probe, String>,
        now_ms: u64,
    ) -> Result<Option<ProxyState>, BusError> {
        let raw: Option<String> = self.kv.conn().hget(keys::PROXY_SEEDS, &probed.id).await?;
        let Some(raw) = raw else {
            return Ok(None);
        };
        let stored = state_of(&raw, &probed.id)?;
        if stored.seed != *probed {
            return Ok(None);
        }
        let checked = stored.checked(check, now_ms);
        Ok(self.write(&checked, Some(&raw)).await?.then_some(checked))
    }

    async fn put_if_absent(&self, state: &ProxyState) -> Result<bool, BusError> {
        let mut conn = self.kv.conn();
        Ok(conn
            .hset_nx(
                keys::PROXY_SEEDS,
                &state.seed.id,
                serde_json::to_string(state)?,
            )
            .await?)
    }

    async fn seed_file_loaded(&self) -> Result<bool, BusError> {
        Ok(self.kv.conn().exists(keys::PROXY_SEED_FILE_LOADED).await?)
    }

    async fn load_seed_file(
        &self,
        seeds: &[ProxySeed],
        now_ms: u64,
    ) -> Result<Option<Vec<String>>, BusError> {
        let mut listed = Vec::with_capacity(seeds.len());
        for seed in seeds {
            let state = serde_json::to_string(&ProxyState::new(seed.clone()))?;
            listed.push(json!([seed.id, state]));
        }
        let keys = [
            keys::PROXY_SEED_FILE_LOADED.to_string(),
            keys::PROXY_SEEDS.to_string(),
        ];
        let cfg = json!({"at": now_ms.to_string(), "seeds": listed});
        Ok(lua::call(&LOAD_ONCE_SCRIPT, &keys, &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?)
    }

    async fn delete(&self, id: &str) -> Result<bool, BusError> {
        let keys = [
            keys::PROXY_SEEDS.to_string(),
            keys::PROXY_RANK.to_string(),
            keys::PROXY_LAST_USED.to_string(),
            keys::PROXY_DOWN.to_string(),
            keys::PROXY_MARKED_ORIGINS.to_string(),
            keys::PROXY_HELD_UP.to_string(),
            keys::PROXY_HELD_UP_WAIT.to_string(),
        ];
        let cfg = json!({
            "id": id,
            "group": GroupKey::of(id, None).as_str(),
            "slowed": keys::proxy_origin_slowed(""),
            "slow_wait": keys::proxy_origin_slow_wait(""),
            "refused": keys::proxy_origin_refused(""),
            "refused_wait": keys::proxy_origin_refused_wait(""),
            "left_out": keys::proxy_origin_left_out(""),
        });
        let removed: u8 = lua::call(&DELETE_SCRIPT, &keys, &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(removed == 1)
    }

    async fn healthy(&self) -> Result<Vec<ProxyState>, BusError> {
        let keys = [keys::PROXY_RANK.to_string(), keys::PROXY_SEEDS.to_string()];
        let raw: Vec<Option<String>> = lua::call(&HEALTHY_SCRIPT, &keys, &json!({}))
            .invoke_async(&mut self.kv.conn())
            .await?;
        raw.into_iter()
            .flatten()
            .map(|json| state_of(&json, "a ranked seed"))
            .collect()
    }

    async fn record_use(
        &self,
        address: &ExitAddress,
        group: &GroupKey,
        origin: &str,
        now_ms: u64,
    ) -> Result<(), BusError> {
        let mut pipe = redis::pipe();
        count_use(&mut pipe, address, group, origin, now_ms);
        let mut conn = self.kv.conn();
        let _: () = pipe.query_async(&mut conn).await?;
        Ok(())
    }

    async fn usage(
        &self,
        seeds: &[&ProxySeed],
        origin: &str,
        limits: Limits,
        now_ms: u64,
    ) -> Result<Vec<SeedUsage>, BusError> {
        if seeds.is_empty() {
            return Ok(Vec::new());
        }
        let window = usage_window(now_ms);
        let listed: Vec<serde_json::Value> = seeds
            .iter()
            .map(|seed| {
                let group = seed.group_key();
                json!({
                    "id": seed.id,
                    "window": seed.window_ms().map(|ms| ms.to_string()),
                    "group": group
                        .named()
                        .then(|| keys::proxy_group_usage(&group, origin, window)),
                })
            })
            .collect();
        let mut cfg = token_cfg(origin, limits, now_ms);
        cfg["seeds"] = listed.into();
        let key = keys::site_tokens(origin);
        let read: Vec<(u64, u64, u64, i64)> =
            lua::call(&USAGE_SCRIPT, std::slice::from_ref(&key), &cfg)
                .invoke_async(&mut self.kv.conn())
                .await?;
        Ok(read
            .into_iter()
            .map(|(used, group_used, running, last_used)| SeedUsage {
                used,
                group_used,
                last_used_at_ms: u64::try_from(last_used).ok(),
                running,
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
        Ok(slow_call(id, origin, retry_after_ms, now_ms)
            .invoke_async(&mut self.kv.conn())
            .await?)
    }

    async fn refuse(&self, id: &str, origin: &str, now_ms: u64) -> Result<u64, BusError> {
        Ok(refuse_call(id, origin, now_ms)
            .invoke_async(&mut self.kv.conn())
            .await?)
    }

    async fn take_token(&self, take: &TokenTake<'_>, now_ms: u64) -> Result<SiteToken, BusError> {
        let key = keys::site_tokens(take.origin);
        let mut cfg = token_cfg(take.origin, take.limits, now_ms);
        cfg["seed"] = take.seed.into();
        cfg["window"] = take.window_ms.to_string().into();
        cfg["needs"] = take.needs_until_ms.to_string().into();
        cfg["avoid"] = take
            .avoid
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .into();
        cfg["fresh"] = fresh_token().into();
        cfg["ends"] = now_ms.saturating_add(take.window_ms).to_string().into();
        let (token, given_at_ms): (String, u64) =
            lua::call(&TOKEN_TAKE_SCRIPT, std::slice::from_ref(&key), &cfg)
                .invoke_async(&mut self.kv.conn())
                .await?;
        Ok(SiteToken { token, given_at_ms })
    }

    async fn drop_token(&self, drop: &TokenDrop) -> Result<bool, BusError> {
        let dropped: u8 = drop_token_call(drop)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(dropped == 1)
    }

    /// The tokens whose window ended are gone: each field expires with its window.
    async fn site_tokens(&self, origin: &str) -> Result<SiteTokens, BusError> {
        let addresses: Vec<String> = self.kv.conn().hkeys(keys::site_tokens(origin)).await?;
        Ok(SiteTokens(
            addresses.iter().map(|a| ExitAddress::from_key(a)).collect(),
        ))
    }

    async fn held_up(&self, id: &str, now_ms: u64) -> Result<u64, BusError> {
        Ok(held_up_call(id, now_ms)
            .invoke_async(&mut self.kv.conn())
            .await?)
    }

    async fn passed(&self, id: &str, origin: &str, started_at_ms: u64) -> Result<bool, BusError> {
        let forgot: u8 = passed_call(id, origin, started_at_ms)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(forgot == 1)
    }

    async fn down(&self, id: &str, now_ms: u64) -> Result<(), BusError> {
        let mut pipe = redis::pipe();
        for cmd in down_cmds(id, now_ms) {
            pipe.add_command(cmd).ignore();
        }
        let _: () = pipe.query_async(&mut self.kv.conn()).await?;
        Ok(())
    }

    async fn leave_out(&self, group: &GroupKey, origin: &str, now_ms: u64) -> Result<(), BusError> {
        let mut pipe = redis::pipe();
        for cmd in left_out_cmds(group, origin, now_ms) {
            pipe.add_command(cmd).ignore();
        }
        let _: () = pipe.query_async(&mut self.kv.conn()).await?;
        Ok(())
    }

    async fn forget_left_out(&self, group: &GroupKey, origin: &str) -> Result<bool, BusError> {
        let forgot: u8 = forget_left_out_call(group, origin)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(forgot == 1)
    }

    async fn marks(&self, sets: &[MarkSet]) -> Result<Vec<HashMap<String, u64>>, BusError> {
        let mut pipe = redis::pipe();
        for set in sets {
            pipe.hgetall(hash(set));
        }
        Ok(pipe.query_async(&mut self.kv.conn()).await?)
    }

    /// Two round trips however many seeds.
    async fn marks_of_seeds(
        &self,
        seeds: &[(&str, &GroupKey)],
        now_ms: u64,
    ) -> Result<Vec<SeedMarks>, BusError> {
        if seeds.is_empty() {
            return Ok(Vec::new());
        }
        let origins = self.marked_origins(now_ms).await?;
        let ids: Vec<&str> = seeds.iter().map(|(id, _)| *id).collect();
        let groups: Vec<&str> = seeds.iter().map(|(_, group)| group.as_str()).collect();
        let mut pipe = redis::pipe();
        pipe.cmd("HMGET")
            .arg(keys::PROXY_DOWN)
            .arg(&ids)
            .cmd("HMGET")
            .arg(keys::PROXY_HELD_UP)
            .arg(&ids);
        for origin in &origins {
            pipe.cmd("HMGET")
                .arg(keys::proxy_origin_slowed(origin))
                .arg(&ids)
                .cmd("HMGET")
                .arg(keys::proxy_origin_refused(origin))
                .arg(&ids)
                .cmd("HMGET")
                .arg(keys::proxy_origin_left_out(origin))
                .arg(&groups);
        }
        let mut conn = self.kv.conn();
        let lists: Vec<Vec<Option<u64>>> = pipe.query_async(&mut conn).await?;
        let mut marks: Vec<SeedMarks> = lists[0]
            .iter()
            .zip(&lists[1])
            .map(|(down, held_up)| SeedMarks {
                down_ends_at_ms: *down,
                held_up_ends_at_ms: *held_up,
                ..SeedMarks::default()
            })
            .collect();
        for (origin, [slowed, refused, left_out]) in
            origins.iter().zip(lists[2..].as_chunks::<3>().0)
        {
            for (i, m) in marks.iter_mut().enumerate() {
                if let Some(ends_at_ms) = slowed[i] {
                    m.slowed.push(SiteMark {
                        origin: origin.clone(),
                        ends_at_ms,
                    });
                }
                if let Some(ends_at_ms) = refused[i] {
                    m.refused.push(SiteMark {
                        origin: origin.clone(),
                        ends_at_ms,
                    });
                }
                if let Some(ends_at_ms) = left_out[i] {
                    m.left_out.push(SiteMark {
                        origin: origin.clone(),
                        ends_at_ms,
                    });
                }
            }
        }
        for m in &mut marks {
            m.slowed.sort_by(|a, b| a.origin.cmp(&b.origin));
            m.refused.sort_by(|a, b| a.origin.cmp(&b.origin));
            m.left_out.sort_by(|a, b| a.origin.cmp(&b.origin));
        }
        Ok(marks)
    }

    async fn origin_exit(
        &self,
        kind: &ScraperKind,
        origin: &str,
    ) -> Result<Option<(ProxyRef, Option<u64>)>, BusError> {
        let key = keys::exit_of_origin(kind, origin);
        let (value, left): (Option<String>, i64) = redis::pipe()
            .get(&key)
            .pttl(&key)
            .query_async(&mut self.kv.conn())
            .await?;
        let kept = value.map(|v| kept(&v, left)).transpose();
        kept.map(Option::flatten).map_err(|err| BusError::Decode {
            key,
            what: "not an exit's binding".into(),
            source: Some(err.into()),
        })
    }

    async fn bind_origin(
        &self,
        kind: &ScraperKind,
        origin: &str,
        binding: &ProxyRef,
        ttl_ms: u64,
    ) -> Result<(), BusError> {
        let mut pipe = redis::pipe();
        for cmd in bind_cmds(kind, origin, binding, ttl_ms)? {
            pipe.add_command(cmd).ignore();
        }
        let _: () = pipe.query_async(&mut self.kv.conn()).await?;
        Ok(())
    }

    fn follow_seeds(&self, shutdown: CancellationToken, hear: Hear<SeedWritten>) {
        let read = |message: &str| seed_written(message).map(|written| vec![written]);
        signals::hear(&self.kv, keys::CH_HELD_SEEDS, shutdown, read, hear);
    }

    fn follow_marks(&self, shutdown: CancellationToken, hear: Hear<MarkChange>) {
        let read = |message: &str| mark_change(message).map(|change| vec![change]);
        signals::hear(&self.kv, keys::CH_HELD_MARKS, shutdown, read, hear);
    }

    fn follow_exits(&self, shutdown: CancellationToken, hear: Hear<ExitBound>) {
        let read = |message: &str| exit_bound(message).map(|bound| vec![bound]);
        signals::hear(&self.kv, keys::CH_HELD_EXITS, shutdown, read, hear);
    }
}

// What task management writes of the proxies in its own writes.

/// How long a usage counter is kept: two windows.
pub(crate) const USAGE_KEPT_MS: u64 = USAGE_WINDOW_MS * 2;

/// What the scripts that choose a site's token read of an address's use against `origin` now: the
/// counters' start this window and the limits.
fn token_cfg(origin: &str, limits: Limits, now_ms: u64) -> serde_json::Value {
    json!({
        "uses_on": keys::proxy_usage_on(origin, usage_window(now_ms)),
        "site_limit": limits.site.to_string(),
        "running_limit": limits.running.to_string(),
        "now": now_ms.to_string(),
    })
}

/// The counters one use of an exit's address (of a seed in `group`) against `origin` increments,
/// each kept [`USAGE_KEPT_MS`].
pub(crate) fn usage_counters(
    address: &ExitAddress,
    group: &GroupKey,
    origin: &str,
    now_ms: u64,
) -> Vec<String> {
    let window = usage_window(now_ms);
    std::iter::once(keys::proxy_usage(address, origin, window))
        .chain(
            group
                .named()
                .then(|| keys::proxy_group_usage(group, origin, window)),
        )
        .collect()
}

/// The commands of [`ProxyStore::record_use`], added to `pipe`.
fn count_use(
    pipe: &mut redis::Pipeline,
    address: &ExitAddress,
    group: &GroupKey,
    origin: &str,
    now_ms: u64,
) {
    for key in usage_counters(address, group, origin, now_ms) {
        pipe.incr(&key, 1)
            .ignore()
            .pexpire(&key, USAGE_KEPT_MS as i64)
            .ignore();
    }
    pipe.hset(keys::PROXY_LAST_USED, address.seed(), now_ms)
        .ignore();
}

/// A mark that doubles, as [`DOUBLING_SCRIPT`] sets it.
struct Doubling {
    mark: fn(&str) -> String,
    last: fn(&str) -> String,
    first_ms: u64,
    most_ms: u64,
    remembered_ms: u64,
    never_on: Option<ProxyKind>,
}

/// A slowing: a site's rate limit, on any seed but a rotating one, whose site token is dropped
/// instead (`tasks::ends::Row::drops_site_token`).
const SLOWING: Doubling = Doubling {
    mark: keys::proxy_origin_slowed,
    last: keys::proxy_origin_slow_wait,
    first_ms: FIRST_SLOW_MS,
    most_ms: MOST_SLOW_MS,
    remembered_ms: SLOW_REMEMBERED_MS,
    never_on: Some(ProxyKind::Rotating),
};

/// A refusal: a site denied the seed's address; never on a rotating seed, whose site token is
/// dropped instead.
const REFUSAL: Doubling = Doubling {
    mark: keys::proxy_origin_refused,
    last: keys::proxy_origin_refused_wait,
    first_ms: FIRST_REFUSED_MS,
    most_ms: MOST_REFUSED_MS,
    remembered_ms: REFUSED_REMEMBERED_MS,
    never_on: Some(ProxyKind::Rotating),
};

/// A seed held up: its proxy held a step up on the way to a site, any site. Marked on every site,
/// so on no origin of its own.
const HELD_UP: Doubling = Doubling {
    mark: held_up_hash,
    last: held_up_wait_hash,
    first_ms: FIRST_SLOW_MS,
    most_ms: MOST_SLOW_MS,
    remembered_ms: SLOW_REMEMBERED_MS,
    never_on: None,
};

/// The hash of the seeds held up, on every site whatever the origin.
fn held_up_hash(_: &str) -> String {
    keys::PROXY_HELD_UP.to_string()
}

/// The hash of the held-up marks' last lengths, on every site whatever the origin.
fn held_up_wait_hash(_: &str) -> String {
    keys::PROXY_HELD_UP_WAIT.to_string()
}

impl Doubling {
    /// One call of [`DOUBLING_SCRIPT`] that sets it on seed `id` on `origin` (`""`: every site)
    /// for the length the site said, if it said one.
    fn call(
        &self,
        id: &str,
        origin: &str,
        said_ms: Option<u64>,
        now_ms: u64,
    ) -> ScriptInvocation<'static> {
        let said = said_ms.map_or(-1, |ms| ms.min(i64::MAX as u64) as i64);
        let keys = [
            (self.mark)(origin),
            (self.last)(origin),
            keys::PROXY_MARKED_ORIGINS.to_string(),
            keys::PROXY_SEEDS.to_string(),
        ];
        let cfg = json!({
            "seed": id,
            "said": said.to_string(),
            "first": self.first_ms.to_string(),
            "most": self.most_ms.to_string(),
            "remembered": self.remembered_ms.to_string(),
            "now": now_ms.to_string(),
            "origin": origin,
            "never_on": self.never_on.map_or("", ProxyKind::as_str),
        });
        lua::call(&DOUBLING_SCRIPT, &keys, &cfg)
    }
}

/// [`ProxyStore::slow`] as one call of [`DOUBLING_SCRIPT`]: replies the wait set.
pub(crate) fn slow_call(
    id: &str,
    origin: &str,
    retry_after_ms: Option<u64>,
    now_ms: u64,
) -> ScriptInvocation<'static> {
    SLOWING.call(id, origin, retry_after_ms, now_ms)
}

/// [`ProxyStore::refuse`] as one call of [`DOUBLING_SCRIPT`]: replies how long the mark is set for.
pub(crate) fn refuse_call(id: &str, origin: &str, now_ms: u64) -> ScriptInvocation<'static> {
    REFUSAL.call(id, origin, None, now_ms)
}

/// [`ProxyStore::held_up`] as one call of [`DOUBLING_SCRIPT`]: replies how long the mark is set
/// for.
pub(crate) fn held_up_call(id: &str, now_ms: u64) -> ScriptInvocation<'static> {
    HELD_UP.call(id, "", None, now_ms)
}

/// [`ProxyStore::passed`] as one call of [`FORGET_SCRIPT`], over every mark that doubles on the site
/// (a seed held up stays so).
pub(crate) fn passed_call(id: &str, origin: &str, started_at_ms: u64) -> ScriptInvocation<'static> {
    let keys: Vec<String> = [SLOWING, REFUSAL]
        .iter()
        .flat_map(|doubling| [(doubling.mark)(origin), (doubling.last)(origin)])
        .collect();
    let cfg = json!({"seed": id, "started_at": started_at_ms.to_string()});
    lua::call(&FORGET_SCRIPT, &keys, &cfg)
}

/// The commands of [`ProxyStore::down`], one transaction.
pub(crate) fn down_cmds(id: &str, now_ms: u64) -> Vec<Cmd> {
    transaction(set_for(keys::PROXY_DOWN, id, DOWN_MS, now_ms))
}

/// The commands of [`ProxyStore::leave_out`], one transaction.
pub(crate) fn left_out_cmds(group: &GroupKey, origin: &str, now_ms: u64) -> Vec<Cmd> {
    let mut cmds = set_for(
        &keys::proxy_origin_left_out(origin),
        group.as_str(),
        LEFT_OUT_MS,
        now_ms,
    );
    let mut marked = redis::cmd("ZADD");
    marked
        .arg(keys::PROXY_MARKED_ORIGINS)
        .arg("GT")
        .arg(now_ms.saturating_add(LEFT_OUT_MS))
        .arg(origin);
    let mut ended = redis::cmd("ZREMRANGEBYSCORE");
    ended
        .arg(keys::PROXY_MARKED_ORIGINS)
        .arg("-inf")
        .arg(now_ms);
    cmds.push(marked);
    cmds.push(ended);
    transaction(cmds)
}

/// [`ProxyStore::forget_left_out`] as one call of [`LEFT_OUT_FORGET_SCRIPT`]: replies 1 when the
/// group was left out on the site.
pub(crate) fn forget_left_out_call(group: &GroupKey, origin: &str) -> ScriptInvocation<'static> {
    let keys = [keys::proxy_origin_left_out(origin)];
    let cfg = json!({"group": group.as_str()});
    lua::call(&LEFT_OUT_FORGET_SCRIPT, &keys, &cfg)
}

/// [`ProxyStore::drop_token`] as one call of [`TOKEN_DROP_SCRIPT`]: replies 1 when it was the
/// site's.
pub(crate) fn drop_token_call(drop: &TokenDrop) -> ScriptInvocation<'static> {
    let keys = [keys::site_tokens(&drop.origin)];
    let cfg = json!({"address": drop.address.to_string()});
    lua::call(&TOKEN_DROP_SCRIPT, &keys, &cfg)
}

/// The commands of [`ProxyStore::bind_origin`], one transaction.
pub(crate) fn bind_cmds(
    kind: &ScraperKind,
    origin: &str,
    binding: &ProxyRef,
    ttl_ms: u64,
) -> Result<Vec<Cmd>, BusError> {
    let key = keys::exit_of_origin(kind, origin);
    let value = serde_json::to_string(binding)?;
    let mut set = redis::cmd("SET");
    set.arg(&key).arg(&value).arg("PX").arg(ttl_ms);
    let mut publish = redis::cmd("PUBLISH");
    publish
        .arg(keys::CH_HELD_EXITS)
        .arg(format!("{key}\t{ttl_ms}\t{value}"));
    Ok(transaction(vec![set, publish]))
}

/// `cmds`, a write and what says it, as one transaction (`MULTI` ... `EXEC`): sent alone or among
/// other commands, no other client's write of the same comes between, so the followers hear the
/// writes in the order they were made and keep what is stored.
fn transaction(cmds: Vec<Cmd>) -> Vec<Cmd> {
    std::iter::once(redis::cmd("MULTI"))
        .chain(cmds)
        .chain(std::iter::once(redis::cmd("EXEC")))
        .collect()
}

/// The hash a set of marks is kept in.
fn hash(set: &MarkSet) -> String {
    match set {
        MarkSet::LeftOut(origin) => keys::proxy_origin_left_out(origin),
        MarkSet::Down => keys::PROXY_DOWN.to_string(),
        MarkSet::HeldUp => keys::PROXY_HELD_UP.to_string(),
        MarkSet::Slowed(origin) => keys::proxy_origin_slowed(origin),
        MarkSet::Refused(origin) => keys::proxy_origin_refused(origin),
    }
}

/// The set of marks a hash keeps, if it is one.
fn set_of(hash: &str) -> Option<MarkSet> {
    if hash == keys::PROXY_DOWN {
        Some(MarkSet::Down)
    } else if hash == keys::PROXY_HELD_UP {
        Some(MarkSet::HeldUp)
    } else if let Some(origin) = hash.strip_prefix(&keys::proxy_origin_slowed("")) {
        Some(MarkSet::Slowed(origin.to_string()))
    } else if let Some(origin) = hash.strip_prefix(&keys::proxy_origin_refused("")) {
        Some(MarkSet::Refused(origin.to_string()))
    } else {
        hash.strip_prefix(&keys::proxy_origin_left_out(""))
            .map(|origin| MarkSet::LeftOut(origin.to_string()))
    }
}

/// Set `field` of `hash` to when it ends, expiring then, and say so.
fn set_for(hash: &str, field: &str, for_ms: u64, now_ms: u64) -> Vec<Cmd> {
    let until = now_ms.saturating_add(for_ms);
    let mut set = redis::cmd("HSETEX");
    set.arg(hash)
        .arg("PX")
        .arg(for_ms)
        .arg("FIELDS")
        .arg(1)
        .arg(field)
        .arg(until);
    let mut publish = redis::cmd("PUBLISH");
    publish
        .arg(keys::CH_HELD_MARKS)
        .arg(format!("{hash}\t{field}\t{until}"));
    vec![set, publish]
}

/// A binding read or heard: its JSON, and the ms it has left; none when gone.
fn kept(value: &str, left_ms: i64) -> Result<Option<(ProxyRef, Option<u64>)>, serde_json::Error> {
    let left = match left_ms {
        ..-1 => return Ok(None),
        -1 => None,
        left => Some(left as u64),
    };
    let binding = serde_json::from_str::<ProxyRef>(value)?;
    Ok(Some((binding, left)))
}

/// A seed's state as stored (`of` names it); one that does not read is the error, with its key.
fn state_of(json: &str, of: &str) -> Result<ProxyState, BusError> {
    serde_json::from_str(json).map_err(|err| BusError::Decode {
        key: keys::PROXY_SEEDS.to_string(),
        what: format!("{of}: not a seed's state"),
        source: Some(err.into()),
    })
}

/// A write of a seed as published on [`keys::CH_HELD_SEEDS`].
fn seed_written(message: &str) -> Result<SeedWritten, String> {
    let (id, state) = match fields(message)[..] {
        [id] => (id, None),
        [id, json] => (
            id,
            Some(Box::new(
                serde_json::from_str(json).map_err(|err| err.to_string())?,
            )),
        ),
        _ => return Err("not `<id>` or `<id>\t<state>`".into()),
    };
    Ok(SeedWritten {
        id: id.to_string(),
        state,
    })
}

/// A change of the marks as published on [`keys::CH_HELD_MARKS`].
fn mark_change(message: &str) -> Result<MarkChange, String> {
    let set = |hash: &str| set_of(hash).ok_or_else(|| format!("{hash:?} holds no marks"));
    match fields(message)[..] {
        [hash, field] => Ok(MarkChange::Removed {
            set: set(hash)?,
            field: field.to_string(),
        }),
        [hash, field, until] => Ok(MarkChange::Set {
            set: set(hash)?,
            field: field.to_string(),
            ends_at_ms: until.parse().map_err(|_| format!("{until:?} is no time"))?,
        }),
        _ => Err("no change of a mark".into()),
    }
}

/// A binding as published on [`keys::CH_HELD_EXITS`]; one that does not read is the error, saying
/// why.
fn exit_bound(message: &str) -> Result<ExitBound, String> {
    let [key, left, value] = fields(message)[..] else {
        return Err("not `<key>\t<ms left>\t<binding>`".into());
    };
    let (kind, origin) = key
        .strip_prefix(&keys::exit_of_origin_prefix())
        .and_then(|rest| rest.split_once(':'))
        .ok_or_else(|| format!("{key:?} is no site's exit"))?;
    let left = left
        .parse()
        .map_err(|_| format!("{left:?} is no time left"))?;
    Ok(ExitBound {
        scraper: kind.to_string(),
        origin: origin.to_string(),
        kept: kept(value, left)
            .map_err(|err| err.to_string())?
            .map(Box::new),
    })
}

#[cfg(test)]
#[path = "../../tests/live/valkey/proxy_pool.rs"]
mod live;

#[cfg(test)]
#[path = "../../tests/unit/valkey/proxy_pool.rs"]
mod tests;
