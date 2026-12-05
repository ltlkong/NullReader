//! What a finished step leaves beyond its task ([`Traces`]), sent in one round trip.

use super::super::conn::{Batch, Kv};
use super::super::proxy_pool::{
    ValkeyProxyStore, bind_cmds, down_cmds, left_out_cmds, passed_call, refuse_call, slow_call,
};
use super::super::{learning, proxy_pool, sessions};
use crate::bus::BusError;
use crate::error::chain;
use crate::model::{ExitBinding, GroupKey};
use crate::proxy_pool::{ProxyStore, SITE_MAX_MS, StepMark};
use crate::sessions::PooledSession;
use crate::tasks::Traces;

/// What one part of the batch is, for the error logged when it fails.
type Part = (&'static str, usize);

pub(super) async fn leave(kv: &Kv, seeds: &ValkeyProxyStore, t: Traces) -> Result<(), BusError> {
    let now = t.now_ms;
    let mut batch = Batch::new();
    let mut parts: Vec<Part> = Vec::new();
    // The reply of a seed's mark that doubles (slowed, refused), with what it is, for its log.
    let mut doubled = None;
    // The first part that failed (a read before the batch, or its write).
    let mut first_err: Option<BusError> = None;

    if let Some(counted) = &t.learn {
        parts.push((
            "learning not counted",
            batch.script(&learning::COUNT_SCRIPT, &learning::count_call(counted)),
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
            StepMark::LeaveOutGroup => {
                // Without the plan's word on the seed, its stored seed's;
                // a seed deleted meanwhile is a group of its own.
                let group = match group {
                    Some(group) => Some(group.clone()),
                    None => match seeds.get(id).await {
                        Ok(Some(state)) => Some(state.seed.group_key()),
                        Ok(None) => Some(GroupKey::of(id, None)),
                        Err(err) => {
                            tracing::error!(error = %chain(&err), "{WHAT}");
                            first_err.get_or_insert(err);
                            None
                        }
                    },
                };
                if let Some(group) = group {
                    tracing::info!(seed_id = %id, group = %group, origin = %site, "proxy group left out on the site");
                    for cmd in left_out_cmds(&group, site, now) {
                        parts.push((WHAT, batch.cmd(cmd)));
                    }
                }
            }
        }
    }
    if let Some(exit) = &t.exit {
        const WHAT: &str = "exit binding not kept";
        let binding = ExitBinding {
            proxy: exit.proxy.clone(),
            bound_at_ms: exit.started_at_ms,
        };
        let ttl = binding.ttl_ms(now, SITE_MAX_MS);
        for cmd in bind_cmds(&exit.scraper, &exit.site.origin, &binding, ttl)? {
            parts.push((WHAT, batch.cmd(cmd)));
        }
        // The session joins the pool with its exit, in one write.
        if let Some(captured) = &exit.captured_session {
            let pooled = PooledSession::new(captured.clone(), binding);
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
    match first_err {
        Some(err) => Err(err),
        None => Ok(()),
    }
}
