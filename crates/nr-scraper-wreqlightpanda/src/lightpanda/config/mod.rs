//! The `lightpanda` section of the config file.

use nr_shared::config::Section;
use serde::Deserialize;

/// The `lightpanda` section: where Lightpanda is reached.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    /// Its DevTools address, a `ws://` or `wss://` URL: the one its `/json/version` names.
    pub cdp_url: String,
}

impl Section for Config {
    const NAME: &'static str = "lightpanda";
}

#[cfg(test)]
#[path = "../../../tests/unit/lightpanda/config/mod.rs"]
mod tests;
