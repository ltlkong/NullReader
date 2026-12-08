//! How a connection drives its browser.

use std::time::Duration;

use chromey::handler::HandlerConfig;
use chromey::spider_network_blocker::intercept_manager::NetworkInterceptManager;

/// The one bound of every command to a browser, whoever drives it: chromey's own default. It is an
/// upper bound, not a wait: the caller bounds a command on its own path by its own deadline first.
pub(crate) const COMMAND_TIMEOUT: Duration =
    Duration::from_millis(chromey::handler::REQUEST_TIMEOUT);

/// The name of the isolated world when the caller names none.
const WORLD: &str = "pilot";

/// A connection's settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// Every page of the connection accepts bad certificates.
    pub ignore_certificate_errors: bool,
    /// The name of the isolated world every script runs in.
    pub world: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            ignore_certificate_errors: false,
            world: WORLD.to_string(),
        }
    }
}

/// How chromey drives every page of the connection.
pub(crate) fn handler_config(settings: &Settings) -> HandlerConfig {
    HandlerConfig {
        // chromey's default is to ignore certificate errors on every page.
        ignore_https_errors: settings.ignore_certificate_errors,
        // No Fetch domain of chromey's on any target (pages, popups, frames).
        request_intercept: false,
        // The HTTP cache is on, as in a person's browser.
        cache_enabled: true,
        service_worker_enabled: true,
        // None of chromey's blocking.
        ignore_visuals: false,
        ignore_stylesheets: false,
        ignore_javascript: false,
        ignore_analytics: false,
        ignore_prefetch: false,
        ignore_ads: false,
        only_html: false,
        intercept_manager: NetworkInterceptManager::Unknown,
        whitelist_patterns: None,
        blacklist_patterns: None,
        extra_headers: None,
        max_bytes_allowed: None,
        max_redirects: None,
        max_main_frame_navigations: None,
        remote_local_policy: false,
        // The window's own size, not an emulated viewport.
        viewport: None,
        request_timeout: COMMAND_TIMEOUT,
        ..HandlerConfig::default()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/browser/settings.rs"]
mod tests;
