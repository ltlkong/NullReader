use serde::{Deserialize, Serialize};

use super::ProxyRef;

/// Things a task can ask of a scraper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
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
        self.into()
    }
}

/// A warm state a scraper instance holds, as it advertises it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WarmKey {
    /// `scheme://host[:port]` it is warm on.
    pub origin: String,
    /// The exit it goes out through, as the step that left it went out (a rotating seed's with its
    /// site token, whose window it ends with); none: directly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit: Option<ProxyRef>,
}

/// What tells warm states apart ([`WarmKey::id`]): the origin, and the exit's seed and address
/// (none: directly).
pub type WarmId<'a> = (&'a str, Option<(&'a str, Option<&'a str>)>);

impl WarmKey {
    /// The warm state of a step on `origin` through `proxy` (none: directly), told apart as every
    /// warm state is.
    pub fn id_of<'a>(origin: &'a str, proxy: Option<&'a ProxyRef>) -> WarmId<'a> {
        (origin, proxy.map(|p| (p.id.as_str(), p.url.as_deref())))
    }

    /// What tells it apart from another warm state: its origin and exit.
    pub fn id(&self) -> WarmId<'_> {
        Self::id_of(&self.origin, self.exit.as_ref())
    }

    /// Whether a step on `origin` through `proxy` (none: directly) runs on it: the same origin and
    /// exit.
    pub fn holds(&self, origin: &str, proxy: Option<&ProxyRef>) -> bool {
        self.id() == Self::id_of(origin, proxy)
    }

    /// Whether it is the same warm state as `other`: the same origin and exit.
    pub fn same(&self, other: &WarmKey) -> bool {
        self.id() == other.id()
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
