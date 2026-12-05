//! A check round: every seed checked together under the check lease.

use nr_shared::proxy_pool::{Probe, ProxyState};

/// What a round's checks come to.
#[derive(Debug, PartialEq)]
pub(super) enum Settled {
    /// The states the checks leave.
    Checked(Vec<ProxyState>),
    /// Every check failed: each seed's id and why its check failed.
    Unreached(Vec<(String, String)>),
}

/// What `probed` (each seed with what its check measured, or why it failed) comes to.
pub(super) fn settle(probed: Vec<(ProxyState, Result<Probe, String>)>, now_ms: u64) -> Settled {
    if !probed.iter().any(|(_, check)| check.is_ok()) {
        return Settled::Unreached(
            probed
                .into_iter()
                .filter_map(|(state, check)| Some((state.seed.id, check.err()?)))
                .collect(),
        );
    }
    Settled::Checked(
        probed
            .into_iter()
            .map(|(state, check)| state.checked(check, now_ms))
            .collect(),
    )
}

#[cfg(test)]
#[path = "../../../tests/unit/services/proxy_pool/round.rs"]
mod tests;
