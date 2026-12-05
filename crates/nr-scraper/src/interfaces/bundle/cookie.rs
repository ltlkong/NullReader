use serde::{Deserialize, Serialize};

/// A cookie's [`SameSite`] attribute: which requests from other sites carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SameSite {
    /// Sent only with requests from its own site.
    Strict,
    /// Sent with requests from its own site, and with a navigation to it from another.
    Lax,
    /// Sent with every request, from any site.
    None,
}

/// A cookie as stored in a session bundle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cookie {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
    /// Without a leading dot.
    pub domain: String,
    /// Set without a `Domain` attribute: only sent to exactly `domain`.
    #[serde(default)]
    pub host_only: bool,
    /// The path it is sent for.
    pub path: String,
    /// Unix seconds; `None` is a session cookie.
    pub expires: Option<f64>,
    /// Sent only over HTTPS.
    #[serde(default)]
    pub secure: bool,
    /// Kept from the page's scripts.
    #[serde(default)]
    pub http_only: bool,
    /// Its [`SameSite`] attribute, when it was set.
    pub same_site: Option<SameSite>,
}

impl Cookie {
    /// Whether it has expired at `now_secs` (Unix seconds); a session cookie never has.
    pub fn is_expired(&self, now_secs: f64) -> bool {
        self.expires.is_some_and(|at| at <= now_secs)
    }

    /// The URL a cookie store sets it from: the origin the browser set it on, its domain and path.
    pub fn origin_url(&self, origin: &str) -> String {
        let scheme = if self.secure || origin.starts_with("https://") {
            "https"
        } else {
            "http"
        };
        let path = if self.path.starts_with('/') {
            self.path.as_str()
        } else {
            "/"
        };
        format!("{scheme}://{}{path}", self.domain)
    }

    /// Normalize a domain as received from a store (`.example.com`).
    pub fn bare_domain(domain: &str) -> &str {
        domain.trim_start_matches('.')
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/bundle/cookie.rs"]
mod tests;
