//! What a tool read of a session after a step ([`SessionState`]), and what a step captured of one
//! for a bundle ([`SessionCapture`]).

use std::collections::BTreeMap;

use super::{AskedByOrigin, BrowserIdentity, Cookie};

/// Browser state an engine read after the fetch.
#[derive(Debug, Default)]
pub struct SessionState {
    /// The complete cookie set after the fetch, not only the new ones.
    pub cookies: Vec<Cookie>,
    /// origin -> key -> value.
    pub local_storage: BTreeMap<String, BTreeMap<String, String>>,
}

/// A session captured from a step, packed into a session bundle.
#[derive(Debug)]
pub struct SessionCapture {
    /// Who the engine presented itself as.
    pub identity: BrowserIdentity,
    /// The client hints each origin asked of it.
    pub asked_hints: AskedByOrigin,
    /// The state the step ended with.
    pub state: SessionState,
}
