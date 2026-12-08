//! The `moli` section of the config file.

use http::Uri;
use nr_shared::config::Section;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};

/// The `moli` section: where moli is reached.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    /// `http://host:9222` (websocket discovered via `/json/version`) or a `ws://` debugger URL.
    /// Checked as the file loads.
    #[serde(deserialize_with = "devtools_address")]
    pub cdp_url: String,
}

/// An `http://`, `https://`, `ws://` or `wss://` URL with a host.
fn devtools_address<'de, D: Deserializer<'de>>(de: D) -> Result<String, D::Error> {
    let url = String::deserialize(de)?;
    let uri = url.parse::<Uri>().ok();
    let host = uri
        .as_ref()
        .and_then(Uri::host)
        .filter(|host| !host.is_empty());
    match (uri.as_ref().and_then(Uri::scheme_str), host) {
        (Some("http" | "https" | "ws" | "wss"), Some(_)) => Ok(url),
        _ => Err(D::Error::custom(format!(
            "cdp_url {url:?} must be an http(s):// or ws(s):// URL with a host"
        ))),
    }
}

impl Section for Config {
    const NAME: &'static str = "moli";
}

#[cfg(test)]
#[path = "../../../tests/unit/moli/config/mod.rs"]
mod tests;
