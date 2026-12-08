use serde::{Deserialize, Serialize};

use super::name::open_name;

/// Coarse scraper class.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize,
    strum::IntoStaticStr,
)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum EngineClass {
    /// Plain HTTP with browser impersonation, no renderer: it fetches replies and lays out no page.
    Http,
    /// Plain HTTP with browser impersonation and a renderer.
    Light,
    /// A real browser.
    Heavy,
}

impl EngineClass {
    /// The name as written (`light`).
    pub fn as_str(self) -> &'static str {
        self.into()
    }
}

open_name! {
    /// A scraper kind: the name a scraper assembly registers under (with its class, in its
    /// declaration, [`crate::producer::Declaration`]), and so the name of its step pool.
    ScraperKind, "scraper kind"
}

#[cfg(test)]
#[path = "../../tests/unit/model/kind.rs"]
mod tests;
