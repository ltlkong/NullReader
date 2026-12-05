use std::sync::Arc;

use http::HeaderMap;

use super::*;
use crate::judge::compile::Compiled;
use crate::judge::seed::DocumentKind;

/// The base seed's set.
pub(super) fn seed() -> Arc<Compiled> {
    crate::judge::judges::base().set()
}

pub(super) fn new(rules: &Arc<Compiled>) -> Inspector {
    Inspector::new(rules, Some(DocumentKind::Sent), Some("utf-8"), 2 << 20)
}

pub(super) fn judge(rules: &Arc<Compiled>, status: u16, headers: &HeaderMap) -> Judging {
    Judging::new(
        rules.clone(),
        Reply {
            status,
            headers,
            asked_url: "https://shop.example/item/1",
            final_url: "https://shop.example/item/1",
        },
        Some(DocumentKind::Sent),
        1_000_000,
        Arc::new(nr_testing::site::PassThrough),
    )
}
