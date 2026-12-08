//! Made-up pooled sessions for the planner's tests.

use std::sync::Arc;

use nr_shared::model::{ProxyKind, ProxyRef, ScraperKind, SessionRef, SiteToken};
use nr_shared::sessions::PooledSession;

/// The exit `id` of `kind` kept, its place known; a rotating one's through the site token
/// `captured`, given at 0, its window 600 s.
pub(crate) fn kept_exit(id: &str, kind: ProxyKind, url: Option<&str>) -> ProxyRef {
    let rotating = kind == ProxyKind::Rotating;
    ProxyRef {
        id: id.into(),
        kind,
        sticky_ms: rotating.then_some(600_000),
        url: url.map(str::to_string),
        market: None,
        place: Some(super::place()),
        group: None,
        exit_ip: None,
        token: rotating.then(|| SiteToken {
            token: "captured".into(),
            given_at_ms: 0,
        }),
    }
}

/// The session `k` that `kind` captured through `exit`.
pub(crate) fn pooled(kind: ScraperKind, exit: ProxyRef) -> Arc<PooledSession> {
    Arc::new(PooledSession::new(
        SessionRef {
            storage_key: "k".into(),
            scraper: kind,
            created_at_ms: 1,
            expires_at_ms: 3_600_000,
            proven: false,
        },
        exit,
    ))
}
