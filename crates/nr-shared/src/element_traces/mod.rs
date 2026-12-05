//! What a site keeps of the elements requested selectors found ([`crate::model::Selector`]), to
//! refind one when its selector stops matching.

#[cfg(test)]
#[path = "../../tests/support/element_traces/memory.rs"]
mod memory;
mod store;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use xxhash_rust::xxh3::xxh3_64;

#[cfg(test)]
pub use memory::MemoryElementTraceStore;
pub use store::ElementTraceStore;

use crate::learning::KEPT_DAYS;
use crate::model::Query;
use crate::time::DAY_MS;

/// A field is forgotten this long (ms) after it was last written.
pub const KEPT_MS: u64 = KEPT_DAYS * DAY_MS;

/// An element as a selector once found it, kept to find it again once the selector finds nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElementTrace {
    /// Its tag name, lower case.
    pub tag: String,
    /// Its attributes but the empty ones, whitespace collapsed, each value cut, the first ones
    /// only.
    pub attributes: BTreeMap<String, String>,
    /// Its own text (its text nodes', not its children's), cut.
    pub text: String,
    /// The tag names from the document's root down to it, space-separated, the nearest kept.
    pub path: String,
    /// Its position among its siblings and each of its ancestors' among theirs, from below the root
    /// down, dot-separated.
    pub place: String,
    /// Its parent element's tag and attributes; none for the root.
    pub parent: Option<ParentTrace>,
    /// Its siblings' tag names, space-separated, the first ones kept.
    pub siblings: String,
    /// Its children's tag names, space-separated, the first ones kept.
    pub children: String,
}

/// An element's parent as its trace keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ParentTrace {
    /// Its tag name, lower case.
    pub tag: String,
    /// Its attributes, as the element's are kept.
    pub attributes: BTreeMap<String, String>,
}

/// A selector's presence on the site.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Presence {
    /// Found nowhere on a page it was read on.
    Missed,
    /// Found on some pages or items and lacking on others.
    Optional,
}

impl Presence {
    /// The name as its flag is kept (`missed`).
    pub fn as_str(self) -> &'static str {
        match self {
            Presence::Missed => "missed",
            Presence::Optional => "optional",
        }
    }
}

/// The trace kept of what a selector last found, and when it is forgotten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptTrace {
    /// The trace.
    pub trace: ElementTrace,
    /// When it is forgotten (unix ms).
    pub forgotten_at_ms: u64,
}

/// What a site keeps of one selector.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeptElement {
    /// The trace of what it last found; none kept.
    pub trace: Option<KeptTrace>,
    /// Its presence; none seen.
    pub presence: Option<Presence>,
    /// Which of the places read it is kept at: the first that keeps any of its fields.
    pub place: usize,
}

/// What one page adds to what is kept of one selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedElement {
    /// The selector, by its key ([`selector_key`]).
    pub selector: String,
    /// The trace of the element it found, in place of the last.
    pub trace: Option<ElementTrace>,
    /// The presence it showed for the first time.
    pub presence: Option<Presence>,
}

/// A selector as its trace is kept by.
pub fn selector_key(query: Query<'_>) -> String {
    let written = match query {
        Query::Css(css) => format!("css {css}"),
        Query::XPath(xpath) => format!("xpath {xpath}"),
    };
    format!("{:016x}", xxh3_64(written.as_bytes()))
}

#[cfg(test)]
#[path = "../../tests/unit/element_traces/mod.rs"]
mod tests;
