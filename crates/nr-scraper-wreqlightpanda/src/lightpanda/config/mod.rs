//! The `lightpanda` section of the config file.

use http::Uri;
use nr_shared::config::Section;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// The `lightpanda` section: where Lightpanda is reached.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    /// Its DevTools address, a `ws://` or `wss://` URL: the one its `/json/version` names.
    /// Checked as the file loads.
    #[serde(deserialize_with = "devtools_address")]
    pub cdp_url: String,
}

/// A `ws://` or `wss://` URL with a host.
fn devtools_address<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let url = String::deserialize(de)?;
    let uri = url.parse::<Uri>().ok();
    let host = uri
        .as_ref()
        .and_then(Uri::host)
        .filter(|host| !host.is_empty());
    match (uri.as_ref().and_then(Uri::scheme_str), host) {
        (Some("ws" | "wss"), Some(_)) => Ok(url),
        _ => Err(D::Error::custom(format!(
            "cdp_url {url:?} must be a ws:// or wss:// URL with a host"
        ))),
    }
}

impl Section for Config {
    const NAME: &'static str = "lightpanda";
}

#[cfg(test)]
#[path = "../../../tests/unit/lightpanda/config/mod.rs"]
mod tests;
