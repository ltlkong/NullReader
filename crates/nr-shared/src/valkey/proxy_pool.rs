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
use crate::bus::{BusError, Hear};
use crate::model::{ExitBinding, GroupKey, ProxyKind, ProxySeed, ScraperKind};
use crate::proxy_pool::{
    DOWN_MS, ExitBound, FIRST_REFUSED_MS, FIRST_SLOW_MS, LEFT_OUT_MS, MOST_REFUSED_MS,
    MOST_SLOW_MS, MarkChange, MarkSet, ProxyState, ProxyStore, REFUSED_REMEMBERED_MS,
    SLOW_REMEMBERED_MS, SeedMarks, SeedUsage, SeedWritten, SiteMark, USAGE_WINDOW_MS, ranked_speed,
    usage_window,
};

static FASTEST_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_fastest.lua")]));
static LOAD_ONCE_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_load_once.lua")]));
pub(crate) static DOUBLING_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_mark_doubling.lua")]));
pub(crate) static FORGET_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/proxy_marks_forget.lua")]));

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

    /// The first `limit` ranked seeds, every one for 0.
    async fn ranked(&self, limit: i64) -> Result<Vec<ProxyState>, BusError> {
        let keys = [keys::PROXY_RANK.to_string(), keys::PROXY_SEEDS.to_string()];
        let raw: Vec<Option<String>> = lua::call(&FASTEST_SCRIPT, &keys, &json!({"limit": limit}))
            .invoke_async(&mut self.kv.conn())
            .await?;
        raw.into_iter()
            .flatten()
            .map(|json| state_of(&json, "a ranked seed"))
            .collect()
    }

    /// Forget every mark on a deleted seed, and on the group of its own (the [`GroupKey`] of a seed
    /// without a group).
    async fn forget(&self, id: &str, own_group: &GroupKey) -> Result<(), BusError> {
        let origins = self.marked_origins(None).await?;
        let mut pipe = redis::pipe();
        removed(&mut pipe, keys::PROXY_DOWN, id);
        for origin in &origins {
            removed(&mut pipe, &keys::proxy_origin_slowed(origin), id);
            pipe.hdel(keys::proxy_origin_slow_wait(origin), id).ignore();
            removed(&mut pipe, &keys::proxy_origin_refused(origin), id);
            pipe.hdel(keys::proxy_origin_refused_wait(origin), id)
                .ignore();
            removed(
                &mut pipe,
                &keys::proxy_origin_left_out(origin),
                own_group.as_str(),
            );
        }
        let _: () = pipe.query_async(&mut self.kv.conn()).await?;
        Ok(())
    }

    /// The sites with marks; with `now_ms`, only those with a mark that has not ended.
    async fn marked_origins(&self, now_ms: Option<u64>) -> Result<Vec<String>, BusError> {
        let mut conn = self.kv.conn();
        let origins: Vec<String> = match now_ms {
            Some(now) => {
                let (origins,): (Vec<String>,) = redis::pipe()
                    .zrembyscore(keys::PROXY_MARKED_ORIGINS, "-inf", now)
                    .ignore()
                    .zrangebyscore(keys::PROXY_MARKED_ORIGINS, format!("({now}"), "+inf")
                    .query_async(&mut conn)
                    .await?;
                origins
            }
            None => conn.zrange(keys::PROXY_MARKED_ORIGINS, 0, -1).await?,
        };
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
        let json = serde_json::to_string(state)?;
        let mut pipe = redis::pipe();
        pipe.hset(keys::PROXY_SEEDS, &state.seed.id, &json).ignore();
        match ranked_speed(state) {
            Some(speed) => pipe.zadd(keys::PROXY_RANK, &state.seed.id, speed).ignore(),
            None => pipe.zrem(keys::PROXY_RANK, &state.seed.id).ignore(),
        };
        pipe.publish(keys::CH_HELD_SEEDS, format!("{}\t{json}", state.seed.id))
            .ignore();
        let mut conn = self.kv.conn();
        let _: () = pipe.query_async(&mut conn).await?;
        Ok(())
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
        let mut conn = self.kv.conn();
        let (removed,): (u64,) = redis::pipe()
            .hdel(keys::PROXY_SEEDS, id)
            .zrem(keys::PROXY_RANK, id)
            .ignore()
            .hdel(keys::PROXY_LAST_USED, id)
            .ignore()
            .publish(keys::CH_HELD_SEEDS, id)
            .ignore()
            .query_async(&mut conn)
            .await?;
        self.forget(id, &GroupKey::of(id, None)).await?;
        Ok(removed > 0)
    }

    async fn fastest(&self, limit: usize) -> Result<Vec<ProxyState>, BusError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        self.ranked(limit as i64).await
    }

    async fn healthy(&self) -> Result<Vec<ProxyState>, BusError> {
        self.ranked(0).await
    }

    async fn record_use(
        &self,
        id: &str,
        group: &GroupKey,
        origin: &str,
        now_ms: u64,
    ) -> Result<(), BusError> {
        let mut pipe = redis::pipe();
        count_use(&mut pipe, id, group, origin, now_ms);
        let mut conn = self.kv.conn();
        let _: () = pipe.query_async(&mut conn).await?;
        Ok(())
    }

    async fn usage(
        &self,
        seeds: &[&ProxySeed],
        origin: &str,
        now_ms: u64,
    ) -> Result<Vec<SeedUsage>, BusError> {
        if seeds.is_empty() {
            return Ok(Vec::new());
        }
        let window = usage_window(now_ms);
        let mut counters: Vec<String> = seeds
            .iter()
            .map(|s| keys::proxy_usage(&s.id, origin, window))
            .collect();
        let groups: Vec<GroupKey> = seeds.iter().map(|s| s.group_key()).collect();
        counters.extend(
            groups
                .iter()
                .filter(|g| g.named())
                .map(|g| keys::proxy_group_usage(g, origin, window)),
        );
        let ids: Vec<&str> = seeds.iter().map(|s| s.id.as_str()).collect();
        let mut pipe = redis::pipe();
        // Explicit MGET / HMGET: the client sends GET / HGET for a single key, whose nil would not
        // decode as one entry.
        pipe.cmd("MGET")
            .arg(&counters)
            .cmd("HMGET")
            .arg(keys::PROXY_LAST_USED)
            .arg(&ids);
        // The steps running through each seed: those whose lease is not over.
        let after_now = format!("({now_ms}");
        for id in &ids {
            pipe.zcount(keys::proxy_running(id), &after_now, "+inf");
        }
        let replies: Vec<redis::Value> = pipe.query_async(&mut self.kv.conn()).await?;
        let mut replies = replies.into_iter();
        let counts: Vec<Option<u64>> = reply(&mut replies, "the usage counters")?;
        let last_used: Vec<Option<u64>> = reply(&mut replies, keys::PROXY_LAST_USED)?;
        let (own, of_groups) = counts.split_at(seeds.len().min(counts.len()));
        let mut of_groups = of_groups.iter();
        let mut usage = Vec::with_capacity(seeds.len());
        for (((seed, group), used), last_used_ms) in
            seeds.iter().zip(&groups).zip(own).zip(last_used)
        {
            let used = used.unwrap_or_default();
            let group_used = if group.named() {
                of_groups.next().copied().flatten().unwrap_or_default()
            } else {
                used
            };
            usage.push(SeedUsage {
                used,
                group_used,
                last_used_at_ms: last_used_ms,
                running: reply(&mut replies, &keys::proxy_running(&seed.id))?,
            });
        }
        Ok(usage)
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
        let origins = self.marked_origins(Some(now_ms)).await?;
        let ids: Vec<&str> = seeds.iter().map(|(id, _)| *id).collect();
        let groups: Vec<&str> = seeds.iter().map(|(_, group)| group.as_str()).collect();
        let mut pipe = redis::pipe();
        pipe.cmd("HMGET").arg(keys::PROXY_DOWN).arg(&ids);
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
            .map(|down| SeedMarks {
                down_ends_at_ms: *down,
                ..SeedMarks::default()
            })
            .collect();
        for (origin, [slowed, refused, left_out]) in
            origins.iter().zip(lists[1..].as_chunks::<3>().0)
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
    ) -> Result<Option<(ExitBinding, Option<u64>)>, BusError> {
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
        binding: &ExitBinding,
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

/// The counters one use of seed `id` (in `group`) against `origin` increments, each kept
/// [`USAGE_KEPT_MS`].
pub(crate) fn usage_counters(id: &str, group: &GroupKey, origin: &str, now_ms: u64) -> Vec<String> {
    let window = usage_window(now_ms);
    std::iter::once(keys::proxy_usage(id, origin, window))
        .chain(
            group
                .named()
                .then(|| keys::proxy_group_usage(group, origin, window)),
        )
        .collect()
}

/// The commands of [`ProxyStore::record_use`], added to `pipe`.
fn count_use(pipe: &mut redis::Pipeline, id: &str, group: &GroupKey, origin: &str, now_ms: u64) {
    for key in usage_counters(id, group, origin, now_ms) {
        pipe.incr(&key, 1)
            .ignore()
            .pexpire(&key, USAGE_KEPT_MS as i64)
            .ignore();
    }
    pipe.hset(keys::PROXY_LAST_USED, id, now_ms).ignore();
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

/// A slowing: a site's rate limit, on any seed.
const SLOWING: Doubling = Doubling {
    mark: keys::proxy_origin_slowed,
    last: keys::proxy_origin_slow_wait,
    first_ms: FIRST_SLOW_MS,
    most_ms: MOST_SLOW_MS,
    remembered_ms: SLOW_REMEMBERED_MS,
    never_on: None,
};

/// A refusal: a site refused the seed, blaming the exit.
const REFUSAL: Doubling = Doubling {
    mark: keys::proxy_origin_refused,
    last: keys::proxy_origin_refused_wait,
    first_ms: FIRST_REFUSED_MS,
    most_ms: MOST_REFUSED_MS,
    remembered_ms: REFUSED_REMEMBERED_MS,
    never_on: Some(ProxyKind::Rotating),
};

impl Doubling {
    /// One call of [`DOUBLING_SCRIPT`] that sets it on seed `id` on `origin` for the length the
    /// site said, if it said one.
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

/// [`ProxyStore::passed`] as one call of [`FORGET_SCRIPT`], over every mark that doubles.
pub(crate) fn passed_call(id: &str, origin: &str, started_at_ms: u64) -> ScriptInvocation<'static> {
    let keys: Vec<String> = [SLOWING, REFUSAL]
        .iter()
        .flat_map(|doubling| [(doubling.mark)(origin), (doubling.last)(origin)])
        .collect();
    let cfg = json!({"seed": id, "started_at": started_at_ms.to_string()});
    lua::call(&FORGET_SCRIPT, &keys, &cfg)
}

/// The commands of [`ProxyStore::down`].
pub(crate) fn down_cmds(id: &str, now_ms: u64) -> Vec<Cmd> {
    set_for(keys::PROXY_DOWN, id, DOWN_MS, now_ms)
}

/// The commands of [`ProxyStore::leave_out`].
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
    cmds
}

/// The commands of [`ProxyStore::bind_origin`].
pub(crate) fn bind_cmds(
    kind: &ScraperKind,
    origin: &str,
    binding: &ExitBinding,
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
    Ok(vec![set, publish])
}

/// The next of a pipeline's `replies` as `T`.
fn reply<T: redis::FromRedisValue>(
    replies: &mut impl Iterator<Item = redis::Value>,
    of: &str,
) -> Result<T, BusError> {
    redis::from_redis_value(replies.next().unwrap_or(redis::Value::Nil)).map_err(|err| {
        BusError::Decode {
            key: of.to_string(),
            what: "not the reply it should be".into(),
            source: Some(err.into()),
        }
    })
}

/// The hash a set of marks is kept in.
fn hash(set: &MarkSet) -> String {
    match set {
        MarkSet::LeftOut(origin) => keys::proxy_origin_left_out(origin),
        MarkSet::Down => keys::PROXY_DOWN.to_string(),
        MarkSet::Slowed(origin) => keys::proxy_origin_slowed(origin),
        MarkSet::Refused(origin) => keys::proxy_origin_refused(origin),
    }
}

/// The set of marks a hash keeps, if it is one.
fn set_of(hash: &str) -> Option<MarkSet> {
    if hash == keys::PROXY_DOWN {
        Some(MarkSet::Down)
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

/// Remove `field` of `hash`, and say so.
fn removed(pipe: &mut redis::Pipeline, hash: &str, field: &str) {
    pipe.hdel(hash, field)
        .ignore()
        .publish(keys::CH_HELD_MARKS, format!("{hash}\t{field}"))
        .ignore();
}

/// A binding read or heard: its JSON, and the ms it has left; none when gone.
fn kept(
    value: &str,
    left_ms: i64,
) -> Result<Option<(ExitBinding, Option<u64>)>, serde_json::Error> {
    let left = match left_ms {
        ..-1 => return Ok(None),
        -1 => None,
        left => Some(left as u64),
    };
    let binding = serde_json::from_str::<ExitBinding>(value)?;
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
