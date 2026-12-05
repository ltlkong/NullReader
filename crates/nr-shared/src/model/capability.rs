use serde::{Deserialize, Serialize};

use super::{ExitBinding, ProxyRef};

/// Things a task can ask of a scraper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Feature {
    /// Route the fetch through a given proxy.
    Proxy,
    /// Start from a stored session bundle.
    Session,
    /// Execute page JavaScript before returning the document.
    Render,
    /// Keep pages parked on recently used origins and reuse them.
    WarmPages,
}

impl Feature {
    /// The name as written (`warm_pages`).
    pub fn as_str(self) -> &'static str {
        match self {
            Feature::Proxy => "proxy",
            Feature::Session => "session",
            Feature::Render => "render",
            Feature::WarmPages => "warm_pages",
        }
    }
}

/// A warm state a scraper instance holds, as it advertises it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarmKey {
    /// `scheme://host[:port]` it is warm on.
    pub origin: String,
    /// The exit it goes out through, as the step that left it went out and when that step began;
    /// none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<ExitBinding>,
}

impl WarmKey {
    /// Whether a step on `origin` through `proxy` (none: directly) runs on it: the same origin and
    /// exit.
    pub fn holds(&self, origin: &str, proxy: Option<&ProxyRef>) -> bool {
        let same_exit = match (&self.exit, proxy) {
            (None, None) => true,
            (Some(exit), Some(proxy)) => exit.proxy.id == proxy.id && exit.proxy.url == proxy.url,
            _ => false,
        };
        self.origin == origin && same_exit
    }

    /// Whether it is the same warm state as `other`: the same origin and exit, whenever each was in
    /// use.
    pub fn same(&self, other: &WarmKey) -> bool {
        self.holds(&other.origin, other.exit.as_ref().map(|e| &e.proxy))
    }
}

/// Live state of one scraper instance, refreshed with every heartbeat.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScraperStatus {
    /// The warm states this instance holds (a page parked, a connection kept open), each once.
    #[serde(default)]
    pub warm: Vec<WarmKey>,
    /// Jobs currently running.
    #[serde(default)]
    pub active: u32,
    /// Jobs it can run at once.
    #[serde(default)]
    pub capacity: u32,
}

impl ScraperStatus {
    /// Whether the planner routes to an instance in `other` as in this one.
    pub fn routes_as(&self, other: &ScraperStatus) -> bool {
        self.warm == other.warm && (self.active < self.capacity) == (other.active < other.capacity)
    }
}
