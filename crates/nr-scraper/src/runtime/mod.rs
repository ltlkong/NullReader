//! The runtime every scraper runs, whichever engine it is assembled with.

mod app;
pub(crate) mod config;
pub(crate) mod services;

pub use app::Scraper;
pub use config::{LightConfig, RuntimeConfig};
