use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use super::{BrowserIdentity, SessionCapture, SessionState};

/// The light engine's built-in identity, as this crate's fixtures keep a copy of it.
static IDENTITY: LazyLock<Arc<BrowserIdentity>> = LazyLock::new(|| {
    Arc::new(
        serde_json::from_str(include_str!(
            "../../../fixtures/interfaces/identity/chrome-158-linux.json"
        ))
        .expect("chrome-158-linux.json"),
    )
});

pub(crate) fn built_in() -> Arc<BrowserIdentity> {
    IDENTITY.clone()
}

/// `state` as captured by the built-in identity, no hints asked.
pub(crate) fn captured(state: SessionState) -> SessionCapture {
    SessionCapture {
        identity: (*crate::engine::light::built_in_identity()).clone(),
        asked_hints: BTreeMap::default(),
        state,
    }
}
