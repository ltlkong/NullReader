//! Tracks which high-entropy client hints ([`crate::interfaces::bundle::Hint`]) each origin asked
//! for during a step.

use std::collections::BTreeSet;
use std::sync::Mutex;

use crate::interfaces::bundle::{AskedByOrigin, Hint};
use http::{HeaderMap, HeaderName};
use url::Url;

/// The origin of `url` as hints are kept by (scheme, host and port), when it is one a browser sends
/// hints to.
fn origin(url: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    (url.scheme() == "https").then(|| url.origin().ascii_serialization())
}

/// What each origin asked for, as a step goes.
#[derive(Default)]
pub(super) struct AskedHints(Mutex<AskedByOrigin>);

impl AskedHints {
    /// Starting from what a session recorded.
    pub(super) fn from(recorded: &AskedByOrigin) -> Self {
        Self(Mutex::new(recorded.clone()))
    }

    /// Note what a navigation's response at `url` asked for.
    pub(super) fn observe(&self, url: &str, headers: &HeaderMap) {
        let accept = HeaderName::from_static("accept-ch");
        if !headers.contains_key(&accept) {
            return;
        }
        let Some(origin) = origin(url) else {
            return;
        };
        let asked: BTreeSet<Hint> = headers
            .get_all(&accept)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .filter_map(Hint::named)
            .collect();
        self.lock().insert(origin, asked);
    }

    /// The hints to send with a request to `url`.
    pub(super) fn for_url(&self, url: &str) -> BTreeSet<Hint> {
        origin(url)
            .and_then(|origin| self.lock().get(&origin).cloned())
            .unwrap_or_default()
    }

    /// Everything asked so far, for a session bundle.
    pub(super) fn recorded(&self) -> AskedByOrigin {
        self.lock().clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, AskedByOrigin> {
        self.0.lock().expect("hints lock")
    }
}

#[cfg(test)]
#[path = "../../tests/unit/engine/hints.rs"]
mod tests;
