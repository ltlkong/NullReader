use std::sync::Arc;

use nr_shared::model::ExitBinding;
use nr_shared::model::{ProxyKind, ProxyRef, ScraperKind, SessionRef};
use nr_shared::sessions::PooledSession;

/// The exit `id` of `kind`, bound at 0 (a rotating one for 600 s), its place known.
pub(crate) fn binding(id: &str, kind: ProxyKind, url: Option<&str>) -> ExitBinding {
    ExitBinding {
        proxy: ProxyRef {
            id: id.into(),
            kind,
            sticky_ms: Some(600_000),
            url: url.map(str::to_string),
            market: None,
            place: Some(crate::services::choice::sample::place()),
            group: None,
            exit_ip: None,
        },
        bound_at_ms: 0,
    }
}

/// The session `k` that `kind` captured through `exit`.
pub(crate) fn pooled(kind: ScraperKind, exit: ExitBinding) -> Arc<PooledSession> {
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
