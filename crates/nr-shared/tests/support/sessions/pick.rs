use super::*;
use crate::model::made_up_kinds::heavy_a;
use crate::model::{ExitPlace, ProxySeed, SessionRef};
use crate::proxy_pool::{ProxyState, SeedUsage, SiteMarks};

/// A healthy seed whose check came out in `country`.
pub(crate) fn seed(id: &str, kind: ProxyKind, country: Option<&str>) -> ProxyCandidate {
    let mut state = ProxyState::new(ProxySeed {
        id: id.into(),
        kind,
        url: (kind != ProxyKind::Local).then(|| format!("http://{id}:1")),
        market: None,
        sticky_ms: (kind == ProxyKind::Rotating).then_some(600_000),
        group: None,
    });
    state.healthy = true;
    state.speed_ms = Some(100);
    state.up_at_ms = Some(1);
    state.exit_place = country.map(|c| ExitPlace {
        country: Some(c.into()),
        timezone: None,
        location: None,
    });
    ProxyCandidate {
        state,
        usage: SeedUsage::default(),
        marks: SiteMarks::default(),
    }
}

/// A session `key` a heavy kind captured at `created` through `seed`, its bundle kept for an hour.
pub(crate) fn session(key: &str, seed: &ProxyCandidate, created: u64) -> PooledSession {
    PooledSession::new(
        SessionRef {
            storage_key: key.into(),
            scraper: heavy_a(),
            created_at_ms: created,
            expires_at_ms: created + 3_600_000,
            proven: false,
        },
        seed.bind("tok", created),
    )
}
