//! Session bundles: the browser state a scraper can resume from.

mod cookie;
mod format;
mod hints;
mod identity;
/// A browser identity and a captured session for this crate's tests.
#[cfg(test)]
#[path = "../../../tests/support/interfaces/bundle/mod.rs"]
pub(crate) mod sample;
mod state;

pub use cookie::{Cookie, SameSite};
pub use format::{BundleError, Manifest, SessionBundle};
pub(crate) use hints::AskedHints;
pub use hints::{AskedByOrigin, Hint};
pub use identity::{
    Brand, BrowserIdentity, BrowserReport, ClientHints, Http2, Priority, Tls, Transport,
};
pub use state::{SessionCapture, SessionState};
