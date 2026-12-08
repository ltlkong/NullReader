//! A site's tokens on a rotating seed (routes.md, **A site's token on a rotating seed**): a
//! rotating seed shows a site one address per token, and a token changes only when the site
//! refuses it, when it ends, or when the site rate-limits it. The two limits count each token
//! apart, as an address of its own ([`super::ExitAddress`]): a calm site sees one address from the
//! seed, a busy one as many as its load needs (owner, 2026-12-08).
//!
//! The proxy pool's store gives a use the site's token under both limits, given first, else a new
//! one ([`super::ProxyStore::take_token`]: one write), and drops one alone
//! ([`super::ProxyStore::drop_token`], in the write that records a step's end, by the ends table's
//! row, `crate::tasks::ends::Row::drops_site_token`).

use std::collections::HashSet;

use super::{ExitAddress, Limits};
use crate::model::ProxyRef;

/// A new token, made only where a store gives one: unique (64 random bits) and alphanumeric
/// (lowercase hex), as a provider reads it in the proxy's user name.
pub fn fresh_token() -> String {
    format!("{:016x}", fastrand::u64(..))
}

/// A new use's take of a site's token on a rotating seed ([`super::ProxyStore::take_token`]).
#[derive(Debug, Clone, Copy)]
pub struct TokenTake<'a> {
    /// The site's origin.
    pub origin: &'a str,
    /// The rotating seed's id.
    pub seed: &'a str,
    /// The seed's window: how long a token lasts from its giving ([`crate::model::ProxySeed::window_ms`]).
    pub window_ms: u64,
    /// Until when the use needs its address (unix ms): a token that ends before is not taken.
    pub needs_until_ms: u64,
    /// The limits a token taken is under.
    pub limits: Limits,
    /// Addresses the use must not take (an earn's: those the site's other sessions go out
    /// through).
    pub avoid: &'a [ExitAddress],
}

/// A site's token of a rotating seed to drop: a step through it ended on a row of the ends table
/// that changes its address. Only that token leaves the site's tokens; the site's others stay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenDrop {
    /// The site's origin.
    pub origin: String,
    /// The address the step went out through: the seed and its token.
    pub address: ExitAddress,
}

/// A site's tokens as read ([`super::ProxyStore::site_tokens`]): every rotating seed's whose
/// window has not ended, each as its address.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteTokens(pub HashSet<ExitAddress>);

impl SiteTokens {
    /// Whether `exit` is an address its seed shows the site now: a rotating seed's while its token
    /// is among the site's; any other seed's always.
    pub fn shows(&self, exit: &ProxyRef) -> bool {
        exit.token.is_none() || self.0.contains(&ExitAddress::of(exit))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/proxy_pool/tokens.rs"]
mod tests;
