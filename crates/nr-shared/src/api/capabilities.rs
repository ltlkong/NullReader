//! What the running system can do now, as `GET /v1/capabilities` answers it.

use serde::{Deserialize, Serialize};

use crate::model::{Format, FormatSpec, ScraperKind};
use crate::producer::Accepts;

/// What the running system can do now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CapabilitiesView {
    /// Formats a request can ask for right now.
    pub formats: Vec<FormatSpec>,
    /// The scrapers that are running now, with what each declared.
    pub scrapers: Vec<ScraperView>,
    /// The parsers that are running now, with what each declared.
    pub parsers: Vec<ParserView>,
    /// Bounds applied to scrape requests.
    pub limits: LimitsView,
}

/// A scraper kind that is running, with what it declared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ScraperView {
    /// The scraper kind, as it registered.
    #[serde(rename = "kind")]
    pub scraper: ScraperKind,
    /// A step of its class, with the features a task can ask of this scraper.
    pub accepts: Accepts,
    /// The files it stores itself.
    pub outputs: Vec<FormatSpec>,
    /// The warm states its instances hold, each an origin through an exit.
    pub warm: usize,
}

/// A parser that is running, with what it declared.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ParserView {
    /// The parser, as it registered.
    pub parser: String,
    /// The files it reads, each with the formats it makes of it.
    pub accepts: Accepts,
    /// Every format it makes, of any of its files.
    pub outputs: Vec<FormatSpec>,
}

/// The bounds a scrape request is held to, and its defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct LimitsView {
    /// `formats` used when a request gives none (empty: a request must name its formats).
    pub default_formats: Vec<Format>,
    /// Most actions one request may carry.
    pub max_actions: usize,
}
