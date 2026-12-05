//! The `chrome` section of the config file.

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
    /// `ConfigError`, naming the file, when the section is absent or does not read, it sets neither
    /// or both of `cdp_url` and `executable`, it sets `launcher` for a running browser, or its
    /// `window` is not `WIDTHxHEIGHT`.
    pub(crate) fn load(file: &ConfigFile) -> anyhow::Result<Self> {
        let invalid = |message: &str| -> anyhow::Error {
            file.invalid(format!("section `{}`: {message}", ChromeSection::NAME))
                .into()
        };
        let s: ChromeSection = file.required_section()?;
        let source = match (s.cdp_url, s.executable) {
            (Some(url), None) => Source::Connect(url),
            (None, Some(path)) => Source::executable(path),
            (None, None) => {
                return Err(invalid(
                    "set `cdp_url` (running browser) or `executable` (launch)",
                ));
            }
            (Some(_), Some(_)) => {
                return Err(invalid("set only one of `cdp_url` and `executable`"));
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
