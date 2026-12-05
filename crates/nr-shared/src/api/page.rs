//! How every list of the API is read: a page at a time, the one way for each.

use serde::{Deserialize, Serialize};

/// How many items a page holds when the caller names no `limit`.
pub const PAGE_LIMIT_DEFAULT: u32 = 100;
/// The most items a caller may ask a page of; a larger `limit` is refused.
pub const PAGE_LIMIT_MOST: u32 = 1_000;

/// The query of every list: how many items, and from where.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::IntoParams))]
#[cfg_attr(feature = "openapi", into_params(parameter_in = Query))]
#[serde(deny_unknown_fields)]
pub struct PageQuery {
    /// How many items at most, 1 to 1,000; 100 when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "openapi", param(minimum = 1, maximum = 1000))]
    pub limit: Option<u32>,
    /// The `next` of the page before; left out for the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

impl PageQuery {
    /// The items asked for: `limit`, or [`PAGE_LIMIT_DEFAULT`] when it is left out.
    pub fn size(&self) -> Option<u32> {
        let size = self.limit.unwrap_or(PAGE_LIMIT_DEFAULT);
        (1..=PAGE_LIMIT_MOST).contains(&size).then_some(size)
    }
}

/// One page of a list: its items, and what to ask the next page after.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Page<Item> {
    /// The page's items, in the list's order.
    pub items: Vec<Item>,
    /// What to pass as `after` for the page that follows; null when this is the last.
    pub next: Option<String>,
}
