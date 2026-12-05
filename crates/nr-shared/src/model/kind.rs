use serde::{Deserialize, Serialize};

use super::name::open_name;

/// Coarse scraper class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum EngineClass {
    /// Plain HTTP with browser impersonation, with a renderer where the scraper has one.
    Light,
    /// A real browser.
    Heavy,
}

impl EngineClass {
    /// Every class.
    pub const ALL: [EngineClass; 2] = [EngineClass::Light, EngineClass::Heavy];

    /// The name as written (`light`).
    pub fn as_str(self) -> &'static str {
        match self {
            EngineClass::Light => "light",
            EngineClass::Heavy => "heavy",
        }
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
