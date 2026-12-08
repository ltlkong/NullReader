//! What a finished step leaves beyond its task ([`Traces`]), sent in one round trip.

use super::super::conn::{Batch, Kv};
use super::super::proxy_pool::{
    ValkeyProxyStore, bind_cmds, down_cmds, drop_token_call, forget_left_out_call, held_up_call,
    left_out_cmds, passed_call, refuse_call, slow_call,
};
use super::super::{learning, proxy_pool, sessions};
use crate::error::chain;
use crate::model::GroupKey;
use crate::proxy_pool::{ProxyStore, SITE_MAX_MS, StepMark};
use crate::sessions::PooledSession;
use crate::stores::BusError;
use crate::tasks::Traces;

/// What one part of the batch is, for the error logged when it fails.
type Part = (&'static str, usize);

pub(super) async fn leave(kv: &Kv, seeds: &ValkeyProxyStore, t: Traces) -> Result<(), BusError> {
    let now = t.now_ms;
    let mut batch = Batch::new();
    let mut parts: Vec<Part> = Vec::new();
    // The reply of a seed's mark that doubles (slowed, refused, held up), with what it is, for its
    // log.
    let mut doubled = None;
    // The reply of a group's left-out mark forgotten, with the group and site, for its log.
    let mut forgot = None;
    // The reply of a site token dropped, with the drop, for its log.
    let mut dropped = None;
    // The first part that failed (a read before the batch, or its write).
    let mut first_err: Option<BusError> = None;

    if let Some(counted) = &t.learn {
        parts.push((
            "learning not counted",
            batch.script(&learning::COUNT_SCRIPT, &learning::count_call(counted, now)),
        ));
    }
    if let Some((id, group, site, mark)) = &t.mark {
        const WHAT: &str = "proxy mark not kept";
        match *mark {
            StepMark::Slow { retry_after_ms } => {
                let at = batch.script(
                    &proxy_pool::DOUBLING_SCRIPT,
                    &slow_call(id, site, retry_after_ms, now),
                );
                doubled = Some((id, site, at, "proxy slowed by the site's rate limit"));
                parts.push((WHAT, at));
            }
            StepMark::Refused => {
                let at = batch.script(&proxy_pool::DOUBLING_SCRIPT, &refuse_call(id, site, now));
                doubled = Some((id, site, at, "proxy marked refused on the site"));
                parts.push((WHAT, at));
            }
            StepMark::HeldUp => {
                let at = batch.script(&proxy_pool::DOUBLING_SCRIPT, &held_up_call(id, now));
                doubled = Some((
                    id,
                    site,
                    at,
                    "proxy held the step up on the way to the site",
                ));
                parts.push((WHAT, at));
            }
            StepMark::Passed { started_at_ms } => parts.push((
                WHAT,
                batch.script(
                    &proxy_pool::FORGET_SCRIPT,
                    &passed_call(id, site, started_at_ms),
                ),
            )),
            StepMark::Down => {
                tracing::info!(seed_id = %id, "proxy down");
                for cmd in down_cmds(id, now) {
                    parts.push((WHAT, batch.cmd(cmd)));
                }
            }
            StepMark::LeaveOutGroup => match group_of(seeds, id, group.as_ref()).await {
                Ok(group) => {
                    tracing::info!(seed_id = %id, group = %group, origin = %site, "proxy group left out on the site");
                    for cmd in left_out_cmds(&group, site, now) {
                        parts.push((WHAT, batch.cmd(cmd)));
                    }
                }
                Err(err) => {
                    tracing::error!(error = %chain(&err), "{WHAT}");
                    first_err.get_or_insert(err);
                }
            },
            StepMark::Replied => {}
        }
        // A reply from the site through the seed: its group's proxy opened the way there.
        if mark.replied() {
            match group_of(seeds, id, group.as_ref()).await {
                Ok(group) => {
                    let at = batch.script(
                        &proxy_pool::LEFT_OUT_FORGET_SCRIPT,
                        &forget_left_out_call(&group, site),
                    );
                    parts.push((WHAT, at));
                    forgot = Some((group, site, at));
                }
                Err(err) => {
                    tracing::error!(error = %chain(&err), "{WHAT}");
                    first_err.get_or_insert(err);
                }
            }
        }
    }
    if let Some(drop) = &t.drop_token {
        let at = batch.script(&proxy_pool::TOKEN_DROP_SCRIPT, &drop_token_call(drop));
        parts.push(("site token not dropped", at));
        dropped = Some((drop, at));
    }
    if let Some(exit) = &t.exit {
        const WHAT: &str = "exit binding not kept";
        // Kept as long as a rotating seed's site token lives, from its giving.
        let ttl = exit.proxy.ttl_ms(now, SITE_MAX_MS);
        for cmd in bind_cmds(&exit.scraper, &exit.site.origin, &exit.proxy, ttl)? {
            parts.push((WHAT, batch.cmd(cmd)));
        }
        // The session joins the pool with its exit, in one write.
        if let Some(captured) = &exit.captured_session {
            let pooled = PooledSession::new(captured.clone(), exit.proxy.clone());
            let call = sessions::add_call(&exit.site.origin, &pooled, None)?;
            parts.push((WHAT, batch.script(&sessions::ADD_SCRIPT, &call)));
        }
    }
    if let Some((origin, storage_key)) = &t.prove_session {
        parts.push((
            "session not marked as having got a page",
            batch.script(
                &sessions::PROVE_SCRIPT,
                &sessions::prove_call(origin, storage_key),
            ),
        ));
    }

    let replies = if batch.is_empty() {
        Vec::new()
    } else {
        batch.run(kv).await?
    };
    let mut said = Vec::new();
    for (what, at) in parts {
        if let Some(Err(err)) = replies.get(at)
            && !said.contains(&what)
        {
            tracing::error!(error = %chain(err), "{what}");
            said.push(what);
            first_err.get_or_insert_with(|| BusError::from(err.clone()));
        }
    }
    if let Some((id, site, at, what)) = doubled
        && let Some(Ok(redis::Value::Int(ms))) = replies.get(at)
        && *ms > 0
    {
        tracing::info!(seed_id = %id, origin = %site, ms = *ms, "{what}");
    }
    if let Some((group, site, at)) = forgot
        && let Some(Ok(redis::Value::Int(1))) = replies.get(at)
    {
        tracing::info!(group = %group, origin = %site, "proxy group no longer left out on the site: a step through it got a reply");
    }
    if let Some((drop, at)) = dropped
        && let Some(Ok(redis::Value::Int(1))) = replies.get(at)
    {
        tracing::info!(seed_id = %drop.address.seed(), origin = %drop.origin, "site token dropped: the seed's next use there goes out through another address");
    }
    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// The group of seed `id`, for a mark on it: the plan's word on it (`planned`), else its stored
/// seed's; a seed deleted meanwhile is a group of its own.
async fn group_of(
    seeds: &ValkeyProxyStore,
    id: &str,
    planned: Option<&GroupKey>,
) -> Result<GroupKey, BusError> {
    if let Some(group) = planned {
        return Ok(group.clone());
    }
    Ok(match seeds.get(id).await? {
        Some(state) => state.seed.group_key(),
        None => GroupKey::of(id, None),
    })
}
