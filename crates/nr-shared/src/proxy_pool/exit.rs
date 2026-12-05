//! Exits kept from earlier ([`ExitBinding`]).

use super::choice::ProxyCandidate;
use crate::held::Weigh;
use crate::model::{ExitBinding, ProxyRef};

/// Whether an exit kept from earlier can be used now ([`ExitBinding::standing`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// It can be used.
    Usable,
    /// It stopped existing: a rotating token's sticky window is over.
    Ended,
    /// It exists, and cannot be used now, for this reason; it may later.
    Unusable(&'static str),
}

impl ExitBinding {
    /// Whether the exit can be used through `seeds` (the healthy seeds the site may go out through,
    /// with their marks on it, [`super::choice::ProxyPool::on_site`]) from now until
    /// `use_ends_at_ms`.
    pub fn standing(&self, seeds: &[ProxyCandidate], use_ends_at_ms: u64) -> Standing {
        if self
            .expires_at_ms()
            .is_some_and(|end| use_ends_at_ms >= end)
        {
            return Standing::Ended;
        }
        match seeds.iter().find(|c| c.id() == self.proxy.id) {
            None => Standing::Unusable("its seed is not healthy, or not one the site may use"),
            Some(c) if c.marks.down => Standing::Unusable("its seed is down"),
            Some(c) if c.marks.left_out => Standing::Unusable("its group is left out on the site"),
            Some(_) => Standing::Usable,
        }
    }
}

/// What a binding weighs as held: its exit's strings.
impl Weigh for ExitBinding {
    fn heap(&self) -> usize {
        self.proxy.heap()
    }
}

/// What a warm state weighs as held: its origin and its exit's strings.
impl Weigh for crate::model::WarmKey {
    fn heap(&self) -> usize {
        self.origin.heap() + self.exit.heap()
    }
}

impl Weigh for ProxyRef {
    fn heap(&self) -> usize {
        let place = self
            .place
            .as_ref()
            .map_or(0, |p| p.country.heap() + p.timezone.heap());
        self.id.heap()
            + self.url.heap()
            + self.market.heap()
            + place
            + self.group.heap()
            + self.exit_ip.heap()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/proxy_pool/exit.rs"]
mod tests;
