//! The `records` output's shape (JSON).
//!
//! ```json
//! { "lists": [ {
//!     "path": "html>body>main>ul.grid>",
//!     "kind": "items",
//!     "fields": [ { "name": "title", "kind": "title", "named_by": "markup", "present": 1.0 } ],
//!     "records": [ { "title": "…", "link": { "text": "…", "url": "https://…" },
//!                    "image": { "url": "https://…", "alt": "…" }, "field_5": null } ]
//! } ] }
//! ```

use serde::Serialize;
use serde::ser::{SerializeMap, Serializer};

#[derive(Debug, Default, Serialize)]
pub(crate) struct RecordsDoc {
    /// Heaviest first (items x median item text).
    pub lists: Vec<List>,
}

impl RecordsDoc {
    pub(crate) fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a records document is JSON")
    }
}

#[derive(Debug, Serialize)]
pub(crate) struct List {
    /// Readable DOM path of the list container.
    pub path: String,
    pub kind: ListKind,
    pub fields: Vec<Field>,
    pub records: Vec<Record>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ListKind {
    /// Repeated sibling elements (cards, rows of a layout, results).
    Items,
    /// Rows of an HTML data table.
    Table,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Field {
    pub name: String,
    pub kind: FieldKind,
    pub named_by: NamedBy,
    /// Share of records that have a value for this field.
    pub present: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FieldKind {
    Text,
    /// `{ "text", "url" }`
    Link,
    /// `{ "url", "alt"? }`
    Image,
    /// The item's heading (or its main link's text).
    Title,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NamedBy {
    /// Element semantics or attributes (`h3`, `time`, `itemprop`, class).
    Markup,
    /// A table header cell.
    Header,
    /// Nothing named it: `field_N` by position.
    Position,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub(crate) enum Value {
    Text(String),
    Link {
        text: String,
        url: String,
    },
    Image {
        url: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        alt: Option<String>,
    },
}

impl Value {
    pub(crate) fn kind(&self) -> FieldKind {
        match self {
            Value::Text(_) => FieldKind::Text,
            Value::Link { .. } => FieldKind::Link,
            Value::Image { .. } => FieldKind::Image,
        }
    }

    /// The human-readable part (used for titles derived from links).
    pub(crate) fn text(&self) -> &str {
        match self {
            Value::Text(text) | Value::Link { text, .. } => text,
            Value::Image { alt, .. } => alt.as_deref().unwrap_or(""),
        }
    }

    pub(crate) fn url(&self) -> Option<&str> {
        match self {
            Value::Text(_) => None,
            Value::Link { url, .. } | Value::Image { url, .. } => Some(url),
        }
    }
}

/// One record: field name to value, serialized as a JSON object in field order.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Record(pub Vec<(String, Option<Value>)>);

impl Record {}

impl Serialize for Record {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in &self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/records/outputs/records/shape.rs"]
mod tests;

/// A record's value by its field's name, for the tests.
#[cfg(test)]
#[path = "../../../../../tests/support/parsers/records/outputs/records/shape.rs"]
mod lookup;
