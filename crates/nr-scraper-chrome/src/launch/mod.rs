//! How stock Chrome is started: the browser the `chrome` section names, with one extra switch.

use cdp_pilot::Build;
use nr_scraper::{HeavyBrowser, OnBrowserLost};

use crate::config::Config;

/// The extra switch for stock Chrome.
const STOCK_CHROME: &[&str] = &["--disable-blink-features=AutomationControlled"];

/// Stock Chrome, with its extra switch.
pub(crate) fn stock_chrome() -> Build {
    Build::with_switches(
        STOCK_CHROME
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
    )
}

/// The stock Chrome `cfg` reaches or launches.
pub(crate) fn browser(cfg: Config, on_lost: OnBrowserLost) -> HeavyBrowser {
    HeavyBrowser::new(cfg.browser, stock_chrome(), on_lost)
}

#[cfg(test)]
#[path = "../../tests/unit/launch/mod.rs"]
mod tests;
