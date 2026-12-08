//! How stock Chrome is started: the browser the `chrome` section names, with its own switches.

use cdp_pilot::Build;

/// Stock Chrome's own switches.
const STOCK_CHROME: &[&str] = &[
    // Overlay scrollbars that take none of the page's width, as on most desktops.
    "--blink-settings=forceAndroidOverlayScrollbar=true",
    "--disable-blink-features=AutomationControlled",
];

/// Stock Chrome, with its own switches.
pub(crate) fn stock_chrome() -> Build {
    Build::with_switches(
        STOCK_CHROME
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
    )
}

#[cfg(test)]
#[path = "../../tests/unit/launch/mod.rs"]
mod tests;
