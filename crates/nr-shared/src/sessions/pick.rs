//! Which of a site's sessions can be lent to a request now.

use std::sync::Arc;

use super::model::PooledSession;
use crate::model::{EngineClass, ProxyKind, ScraperKind};
use crate::proxy_pool::choice::{self, Exits, ProxyCandidate};
use crate::proxy_pool::{ProxyState, Standing};

/// The request a session is picked for, and what its exits are now.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    /// The request's country.
    pub country: &'a str,
    /// The healthy seeds that may carry traffic to the site, with their marks on it.
    pub seeds: &'a [ProxyCandidate],
    /// Which kinds of exit the site may go out through.
    pub exits: Exits,
    /// The time it is asked at (unix ms).
    pub now_ms: u64,
}

/// A session not lent because its exit cannot be used now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeftOut {
    /// The storage key of the session's bundle.
    pub storage_key: String,
    /// The seed it goes out through.
    pub seed: String,
}

/// The site's sessions for one request.
#[derive(Debug, Clone, Default)]
pub struct Picked {
    /// Those that can be lent now, in the order to try them.
    usable: Vec<Arc<PooledSession>>,
    /// Those not lent because their exit cannot be used now.
    pub left_out: Vec<LeftOut>,
    /// The lifetime measured for the site's sessions for the request's country (0: they are not
    /// reusable).
    pub lifetime_ms: Option<u64>,
}

impl Picked {
    /// The sessions that can be lent now, in the order to try them.
    pub fn usable(&self) -> &[Arc<PooledSession>] {
        &self.usable
    }

    /// The session a step of `kind` carries.
    pub fn for_step(
        &self,
        kind: &ScraperKind,
        class: EngineClass,
        through_proxies: bool,
        dead: &[String],
    ) -> Option<&Arc<PooledSession>> {
        self.usable.iter().find(|s| {
            s.carried_by(kind, class)
                && (through_proxies || s.exit.proxy.kind == ProxyKind::Local)
                && !dead.iter().any(|key| key == s.storage_key())
        })
    }

    /// What a plan that carries no session says of the sessions left out (`model::Plan::notes`).
    pub fn note(&self) -> Option<String> {
        if self.left_out.is_empty() {
            return None;
        }
        let which: Vec<String> = self
            .left_out
            .iter()
            .map(|l| format!("{} goes out only through seed {}", l.storage_key, l.seed))
            .collect();
        Some(format!(
            "the site's sessions were left out: {}, and that seed is not healthy, or is down \
             or left out on the site; they stay in the pool; planned without a session",
            which.join("; ")
        ))
    }

    /// Start `turn` places further on, so that successive requests start at successive sessions.
    pub(super) fn turned(mut self, turn: u64) -> Self {
        if self.usable.len() > 1 {
            let by = (turn % self.usable.len() as u64) as usize;
            self.usable.rotate_left(by);
        }
        self
    }
}

/// Sort `sessions` (a site's, each once) into those lent to `ask` now and those left out.
pub(super) fn standing(
    sessions: Vec<Arc<PooledSession>>,
    lifetime_ms: Option<u64>,
    ask: &Ask<'_>,
) -> Picked {
    let now = ask.now_ms;
    let mut lendable: Vec<Arc<PooledSession>> = sessions
        .into_iter()
        .filter(|s| s.ends_at_ms() > now)
        .filter(|s| ask.exits.allows(s.exit.proxy.kind))
        .filter(|s| lifetime_ms.is_none_or(|life| s.session.age_at(now) < life))
        .collect();
    of_country(
        &mut lendable,
        ask.country,
        ask.seeds.iter().map(|c| &c.state),
    );
    lendable.sort_by(|a, b| a.storage_key().cmp(b.storage_key()));
    let (usable, unusable): (Vec<_>, Vec<_>) = lendable
        .into_iter()
        .partition(|s| s.exit.standing(ask.seeds, now) == Standing::Usable);
    Picked {
        usable,
        lifetime_ms,
        left_out: unusable
            .iter()
            .map(|s| LeftOut {
                storage_key: s.storage_key().to_string(),
                seed: s.exit.proxy.id.clone(),
            })
            .collect(),
    }
}

/// Keep of `sessions` (a site's) those of a request of `country`.
pub fn of_country<'a>(
    sessions: &mut Vec<Arc<PooledSession>>,
    country: &str,
    seeds: impl IntoIterator<Item = &'a ProxyState>,
) {
    let is = |c: Option<&str>| c.is_some_and(|c| c.eq_ignore_ascii_case(country));
    let served = choice::serves(seeds, country) || sessions.iter().any(|s| is(s.country()));
    if served {
        sessions.retain(|s| is(s.country()));
    }
}

#[cfg(test)]
#[path = "../../tests/support/sessions/pick.rs"]
pub(super) mod sample;
#[cfg(test)]
#[path = "../../tests/unit/sessions/pick.rs"]
mod tests;
