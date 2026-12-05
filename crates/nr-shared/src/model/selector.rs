//! What a request reads off its page by name ([`crate::api::ScrapeRequest::selectors`]).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A request's selectors, by the name each value is answered under.
pub type Selectors = BTreeMap<String, Selector>;

/// One value to read off the page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Selector {
    /// A CSS selector, read by the Selectors standard on the page as it is delivered.
    #[cfg_attr(feature = "openapi", schema(example = "h1.title"))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
    /// An XPath 1.0 expression.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xpath: Option<String>,
    /// The element's attribute to read, as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribute: Option<String>,
    /// True to read the element's HTML, its own tags included, in place of its text.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub html: bool,
    /// True for every element it finds, as a list in page order; absent, the first, or null when
    /// none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub all: bool,
    /// The name of one of the request's own `capture` actions: read on the snapshot it took alone.
    #[cfg_attr(feature = "openapi", schema(example = "page1"))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capture: Option<String>,
}

/// How a selector finds what it reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Query<'a> {
    /// A CSS selector.
    Css(&'a str),
    /// An XPath 1.0 expression.
    XPath(&'a str),
}

impl Selector {
    /// How it finds what it reads: its CSS selector or its XPath; none when it names both or
    /// neither.
    pub fn query(&self) -> Option<Query<'_>> {
        match (&self.css, &self.xpath) {
            (Some(css), None) => Some(Query::Css(css)),
            (None, Some(xpath)) => Some(Query::XPath(xpath)),
            _ => None,
        }
    }
}
