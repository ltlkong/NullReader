//! The `selected` output's shape (JSON).
//!
//! ```json
//! {
//!   "values": { "price": "$5", "tags": ["new", "sale"], "rating": null, "titles": ["A", null] },
//!   "refound": { "price": 0.86 },
//!   "failed": { "rating": "…" }
//! }
//! ```

use std::collections::BTreeMap;

use serde::Serialize;

/// A selector's value: of the first element found, a string, or null when none is found or it has
/// not the attribute read; of all, a list; on a capture taken in a loop, a list of either, a value a
/// turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum Value {
    One(Option<String>),
    All(Vec<String>),
    Turns(Vec<Value>),
}

/// What the selectors read off the page, each by its name.
#[derive(Debug, Default, PartialEq, Serialize)]
pub(crate) struct Selected {
    /// Each selector's value.
    pub values: BTreeMap<String, Value>,
    /// The selectors that found nothing and were read by the element they found on an earlier page
    /// of the site and place.
    pub refound: BTreeMap<String, f64>,
    /// The selectors that could not be read, by name: why.
    pub failed: BTreeMap<String, String>,
}

impl Selected {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("the selected output is JSON")
    }
}
