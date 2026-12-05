//! Every address one way: the planner's URL cleaning ([`nr_shared::site::normalize`]).

use nr_shared::site::{UrlCleaner, normalize};
use serde::{Deserialize, Serialize};
use url::Url;

/// Why an address is not asked: no address to ask, as [`Writing::of`] reads it.
pub(crate) const NOT_ASKED: &str = "not asked: no address to ask (no web address, refused by the cleaning rules, or a private host)";

/// An address written one way, as a parent keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Addr {
    /// Where a child is asked.
    pub url: String,
    /// What the address is seen and collected by: equal for two ways of writing one page.
    pub identity: String,
}

/// An address written one way, with its parts to read its host and path by.
#[derive(Debug, Clone)]
pub(crate) struct Found {
    pub addr: Addr,
    pub parsed: Url,
}

/// How a parent writes the addresses it is given.
#[derive(Clone, Copy)]
pub(crate) struct Writing<'a> {
    pub cleaner: &'a dyn UrlCleaner,
    pub allow_private: bool,
}

impl std::fmt::Debug for Writing<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Writing")
            .field("allow_private", &self.allow_private)
            .finish_non_exhaustive()
    }
}

impl Writing<'_> {
    /// `raw` written one way; none for an address that is not one to ask.
    pub(crate) fn of(&self, raw: &str) -> Option<Found> {
        let normalized = normalize(raw, self.allow_private, self.cleaner).ok()?;
        let parsed = Url::parse(&normalized.url).ok()?;
        Some(Found {
            addr: Addr {
                url: normalized.url,
                identity: normalized.identity,
            },
            parsed,
        })
    }
}

impl Addr {
    /// The address kept, with its parts again; none for one that does not read.
    pub(crate) fn found(&self) -> Option<Found> {
        Some(Found {
            parsed: Url::parse(&self.url).ok()?,
            addr: self.clone(),
        })
    }
}
