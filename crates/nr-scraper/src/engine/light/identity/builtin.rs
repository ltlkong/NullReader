//! The identity light presents without a session of a browser's.

use std::sync::{Arc, LazyLock};

use crate::interfaces::bundle::BrowserIdentity;

/// How a step's record names it (`StepRecord::identity`).
pub(super) const NAME: &str = "builtin/chrome-158-linux";

static IDENTITY: LazyLock<Arc<BrowserIdentity>> = LazyLock::new(|| {
    Arc::new(
        serde_json::from_str(include_str!("chrome-158-linux.json")).expect("chrome-158-linux.json"),
    )
});

/// The built-in identity (see the module), read once.
pub fn built_in() -> Arc<BrowserIdentity> {
    IDENTITY.clone()
}
