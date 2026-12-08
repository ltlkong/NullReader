//! An exit's address (routes.md, **Limits**): what a site sees a use come from, and what the two
//! limits count a use by (owner, 2026-12-08: a rotating seed counted by its token, its one
//! address). An `isp` or `local` seed has one, its own, the seed; a rotating seed one per site's
//! token ([`super::tokens`]), the seed and the token, of which a new use on a site takes one under
//! both limits, a new one when none is.

use std::fmt;

use crate::model::{ProxyRef, ProxySeed};

/// An exit's address: a seed's own, or a rotating seed's through one of its site tokens.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ExitAddress {
    seed: String,
    token: Option<String>,
}

impl ExitAddress {
    /// The address `exit` goes out through: a rotating seed's through the token it carries.
    pub fn of(exit: &ProxyRef) -> Self {
        Self {
            seed: exit.id.clone(),
            token: exit.token.as_ref().map(|t| t.token.clone()),
        }
    }

    /// Seed `seed`'s address through its site token `token`.
    pub fn through(seed: &str, token: &str) -> Self {
        Self {
            seed: seed.to_string(),
            token: Some(token.to_string()),
        }
    }

    /// The address every use of `seed` goes out through, on every site: an `isp` or `local`
    /// seed's own; none for a rotating seed, whose address on a site is the site's token its use
    /// takes ([`super::ProxyStore::take_token`]).
    pub fn own(seed: &ProxySeed) -> Option<Self> {
        seed.window_ms().is_none().then(|| Self {
            seed: seed.id.clone(),
            token: None,
        })
    }

    /// An address as the store keys it ([`fmt::Display`]).
    pub fn from_key(key: &str) -> Self {
        match key.split_once(TOKEN_SEPARATOR) {
            Some((seed, token)) => Self::through(seed, token),
            None => Self {
                seed: key.to_string(),
                token: None,
            },
        }
    }

    /// The seed's id.
    pub fn seed(&self) -> &str {
        &self.seed
    }

    /// The site's token it goes out through, a rotating seed's.
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }
}

/// Between a seed's id and its token in an address's key: no seed's id holds it
/// ([`ProxySeed::validate`]).
const TOKEN_SEPARATOR: char = '/';

impl fmt::Display for ExitAddress {
    /// As the store keys it: the seed's id, and through a site token the id, `/` and the token
    /// (the scripts' `exit_address.lua` writes it so too).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.token {
            Some(token) => write!(f, "{}{TOKEN_SEPARATOR}{token}", self.seed),
            None => f.write_str(&self.seed),
        }
    }
}

/// The two limits an address is counted against (routes.md, **Limits**), soft: a use goes behind
/// the addresses under them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// `proxies.site_limit`: uses of the address against one site in the usage window
    /// ([`super::USAGE_WINDOW_MS`]).
    pub site: u64,
    /// `proxies.seed_limit`: steps running through the address at once, on any site.
    pub running: u64,
}

#[cfg(test)]
#[path = "../../tests/unit/proxy_pool/address.rs"]
mod tests;
