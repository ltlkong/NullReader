//! The `chrome` section of the config file.

use std::net::Ipv6Addr;
use std::path::PathBuf;

use nr_scraper::interfaces::tool::{BrowserConfig, BrowserSettings, Source};
use nr_shared::config::{ConfigFile, Section};
use serde::Deserialize;

#[derive(Debug, Clone)]
pub(crate) struct Config {
    /// The browser: where it is, and page limits.
    pub browser: BrowserConfig,
}

/// The `chrome` section as written: where the browser is and its settings.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChromeSection {
    #[serde(default)]
    cdp_url: Option<String>,
    #[serde(default)]
    cdp_address: Option<String>,
    #[serde(default)]
    executable: Option<PathBuf>,
    #[serde(flatten)]
    browser: BrowserSettings,
}

impl Section for ChromeSection {
    const NAME: &'static str = "chrome";
}

impl Config {
    /// The `chrome` section of `file`.
    ///
    /// # Errors
    /// `ConfigError`, naming the file, when the section is absent or invalid, the browser
    /// source is ambiguous, or the settings do not apply to that source.
    pub(crate) fn load(file: &ConfigFile) -> anyhow::Result<Self> {
        let invalid = |message: &str| -> anyhow::Error {
            file.invalid(format!("section `{}`: {message}", ChromeSection::NAME))
                .into()
        };
        let s: ChromeSection = file.required_section()?;
        let source = match (s.cdp_url, s.cdp_address, s.executable) {
            (Some(url), None, None) => Source::Connect(url),
            (None, Some(address), None) => {
                let valid = address.rsplit_once(':').is_some_and(|(host, port)| {
                    let host_ok = if let Some(ip) =
                        host.strip_prefix('[').and_then(|h| h.strip_suffix(']'))
                    {
                        ip.parse::<Ipv6Addr>().is_ok()
                    } else {
                        !host.is_empty()
                            && host
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    };
                    host_ok && port.parse::<u16>().is_ok_and(|p| p != 0)
                });
                if !valid {
                    return Err(invalid("`cdp_address` must be a host and port"));
                }
                Source::Discover(address)
            }
            (None, None, Some(path)) => Source::executable(path),
            _ => {
                return Err(invalid(
                    "set only one of `cdp_address`, `cdp_url`, and `executable`",
                ));
            }
        };
        Ok(Self {
            browser: s.browser.config(source).map_err(|err| invalid(&err))?,
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/config/mod.rs"]
mod tests;
