//! What the connected browser can do, as it has told so far.

use std::collections::BTreeSet;

/// The commands the browser said it does not implement, of this connection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub(crate) unsupported: BTreeSet<String>,
}

impl Capabilities {
    /// False once the browser answered that it does not implement `method` (`Domain.command`).
    pub fn supports(&self, method: &str) -> bool {
        !self.unsupported.contains(method)
    }

    /// The commands it said it lacks.
    pub fn unsupported(&self) -> impl Iterator<Item = &str> {
        self.unsupported.iter().map(String::as_str)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/browser/capabilities.rs"]
mod tests;
