//! The proxy pool's state.

#[cfg(feature = "server")]
pub mod choice;
#[cfg(feature = "server")]
mod exit;
#[cfg(feature = "server")]
pub(crate) mod held;
mod marks;
#[cfg(all(test, feature = "server"))]
#[path = "../../tests/support/proxy_pool/memory.rs"]
mod memory;
#[cfg(feature = "server")]
mod place;
#[cfg(feature = "server")]
mod store;

use serde::{Deserialize, Serialize};

use crate::model::{ExitPlace, ProxyRef, ProxySeed};

#[cfg(feature = "server")]
pub use exit::Standing;
#[cfg(feature = "server")]
pub use held::{HeldExits, HeldSeeds, SITE_MAX_MS};
pub use marks::{
    DOWN_MS, FIRST_REFUSED_MS, FIRST_SLOW_MS, LEFT_OUT_MS, MOST_REFUSED_MS, MOST_SLOW_MS, MarkSet,
    REFUSED_REMEMBERED_MS, SLOW_REMEMBERED_MS, SeedMarks, SiteMark, SiteMarks, StepMark,
};
#[cfg(all(test, feature = "server"))]
pub use memory::MemoryProxyStore;
#[cfg(feature = "server")]
pub use place::{PlaceUnknown, ShownPlace, shown_place};
#[cfg(feature = "server")]
pub(crate) use store::ranked_speed;
#[cfg(feature = "server")]
pub use store::{
    ExitBound, MarkChange, ProxyStore, SeedUsage, SeedWritten, USAGE_WINDOW_MS, usage_window,
};

/// A seed and what the health checks last measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProxyState {
    /// The seed as it is defined.
    #[serde(flatten)]
    pub seed: ProxySeed,
    /// Whether the last health check succeeded.
    pub healthy: bool,
    /// Latency of the last successful check, in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_ms: Option<u64>,
    /// The IP address the proxy exits from, as the last check saw it (none when it saw none, or
    /// failed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_ip: Option<String>,
    /// Where that exit comes out, as the last check placed it (none when it placed it nowhere, or
    /// failed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_place: Option<ExitPlace>,
    /// Why the last health check failed; none once one passed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check_error: Option<String>,
    /// Start of the current healthy streak (unix milliseconds).
    #[serde(
        rename = "up_since_ms",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub up_at_ms: Option<u64>,
    /// Number of successful health checks.
    pub ok_checks: u64,
    /// Number of failed health checks.
    pub fail_checks: u64,
    /// Time of the last health check (unix milliseconds).
    #[serde(
        rename = "last_check_ms",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub checked_at_ms: Option<u64>,
}

impl ProxyState {
    /// A seed not checked yet: not healthy, nothing measured.
    pub fn new(seed: ProxySeed) -> Self {
        Self {
            seed,
            healthy: false,
            speed_ms: None,
            exit_ip: None,
            exit_place: None,
            check_error: None,
            up_at_ms: None,
            ok_checks: 0,
            fail_checks: 0,
            checked_at_ms: None,
        }
    }

    /// The connection to hand a scraper through the seed, the address `url` (a rotating seed's
    /// carries its token: [`ProxySeed::url_for`]), with what its check measured now.
    pub fn exit_through(&self, url: Option<String>) -> ProxyRef {
        ProxyRef {
            id: self.seed.id.clone(),
            kind: self.seed.kind,
            url,
            market: self.seed.market.clone(),
            sticky_ms: self.seed.sticky_ms,
            place: self.exit_place.clone(),
            group: self.seed.group.clone(),
            exit_ip: self.exit_ip.clone(),
        }
    }

    /// A fresh connection through the seed.
    pub fn exit(&self, token: &str) -> ProxyRef {
        self.exit_through(self.seed.url_for(token))
    }

    /// The country its exit comes out in, as its last check placed it.
    pub fn country(&self) -> Option<&str> {
        self.exit_place.as_ref()?.country.as_deref()
    }

    /// The seed redefined: the check counters stay.
    #[must_use]
    pub fn redefined(self, seed: ProxySeed) -> Self {
        if self.seed.kind == seed.kind && self.seed.url == seed.url {
            return Self { seed, ..self };
        }
        Self {
            ok_checks: self.ok_checks,
            fail_checks: self.fail_checks,
            ..Self::new(seed)
        }
    }

    /// Fold in a health check: what it measured, or why it failed.
    #[must_use]
    pub fn checked(mut self, check: Result<Probe, String>, now_ms: u64) -> Self {
        self.checked_at_ms = Some(now_ms);
        match check {
            Ok(probe) => {
                if !self.healthy || self.up_at_ms.is_none() {
                    self.up_at_ms = Some(now_ms);
                }
                self.healthy = true;
                self.ok_checks += 1;
                self.speed_ms = Some(probe.latency_ms);
                self.exit_ip = probe.exit_ip;
                self.exit_place = probe.place;
                self.check_error = None;
            }
            Err(why) => {
                self.healthy = false;
                self.fail_checks += 1;
                self.up_at_ms = None;
                self.exit_ip = None;
                self.exit_place = None;
                self.check_error = Some(why);
            }
        }
        self
    }
}

/// A seed as the proxy API shows it: its state and the marks on it now.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ProxyStatus {
    /// The seed and what its checks last measured.
    #[serde(flatten)]
    pub state: ProxyState,
    /// The marks on the seed now.
    pub marks: SeedMarks,
}

/// Result of one successful health check.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    /// How long the check took, in milliseconds.
    pub latency_ms: u64,
    /// The exit's IP, when the check service said it.
    pub exit_ip: Option<String>,
    /// Where the exit comes out, when the check service said.
    pub place: Option<ExitPlace>,
}

#[cfg(test)]
#[path = "../../tests/unit/proxy_pool/mod.rs"]
mod tests;
