//! The `chrome` section of the config file.

use std::net::Ipv6Addr;
use std::path::PathBuf;

use cdp_pilot::Window;
use nr_scraper::interfaces::tool::{BrowserConfig, BrowserSettings, Source};
use nr_shared::config::{ConfigFile, Section};
use serde::Deserialize;

/// The `chrome` section as written: where the browser is, its settings, and the window its pages
/// are opened in.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChromeSection {
    #[serde(default)]
    cdp_url: Option<String>,
    #[serde(default)]
    cdp_address: Option<String>,
    #[serde(default)]
    executable: Option<PathBuf>,
    /// `WIDTHxHEIGHT`.
    #[serde(default = "window")]
    window: String,
    #[serde(flatten)]
    browser: BrowserSettings,
}

impl Section for ChromeSection {
    const NAME: &'static str = "chrome";
}

fn window() -> String {
    "1366x768".into()
}

/// The browser the `chrome` section names, and the window each of its pages is opened in.
#[derive(Debug)]
pub(crate) struct Chrome {
    /// Where the browser is, and how it is started when launched.
    pub browser: BrowserConfig,
    /// Its pages' window: the configured size, where the browser puts it, on every browser
    /// whichever way it is reached.
    pub window: Window,
}

/// The browser the `chrome` section of `file` names: where it is, its settings, and its pages'
/// window.
///
/// # Errors
/// `ConfigError`, naming the file, when the section is absent or invalid, the browser source is
/// ambiguous, the settings do not apply to that source, or the window is not `WIDTHxHEIGHT`.
pub(crate) fn load(file: &ConfigFile) -> anyhow::Result<Chrome> {
    let invalid = |message: &str| -> anyhow::Error {
        file.invalid(format!("section `{}`: {message}", ChromeSection::NAME))
            .into()
    };
    let s: ChromeSection = file.required_section()?;
    let source = match (s.cdp_url, s.cdp_address, s.executable) {
        (Some(url), None, None) => Source::Connect(url),
        (None, Some(address), None) => {
            let valid = address.rsplit_once(':').is_some_and(|(host, port)| {
                let host_ok =
                    if let Some(ip) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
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
    let window = s
        .window
        .split_once('x')
        .and_then(|(w, h)| {
            Some(Window::sized(
                w.trim().parse().ok()?,
                h.trim().parse().ok()?,
            ))
        })
        .ok_or_else(|| {
            invalid(&format!(
                "invalid window {:?}, expected WIDTHxHEIGHT",
                s.window
            ))
        })?;
    Ok(Chrome {
        browser: s.browser.config(source).map_err(|err| invalid(&err))?,
        window,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/config/mod.rs"]
mod tests;
