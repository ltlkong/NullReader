//! Every address one way: the planner's URL cleaning ([`nr_shared::site::normalize`]), bounded in
//! length, for a request's address and an address a parent is given alike ([`write`]).

use nr_shared::site::{NormalizedUrl, UrlCleaner, UrlError, normalize};
use serde::{Deserialize, Serialize};
use url::Url;

/// The longest address the planner writes, in bytes, as given.
pub(crate) const URL_MOST_BYTES: usize = 8_192;

/// Why an address is not asked: no address to ask, as [`Writing::of`] reads it.
pub(crate) const NOT_ASKED: &str = "not asked: no address to ask (no web address, longer than the planner writes, refused by the cleaning rules, or a private host)";

/// Why an address is none the planner writes.
#[derive(Debug, thiserror::Error)]
pub(crate) enum AddressError {
    /// It is longer than [`URL_MOST_BYTES`].
    #[error("url is longer than {URL_MOST_BYTES} bytes")]
    TooLong,
    /// The cleaning refused it, or it is no web address, or its host is private.
    #[error(transparent)]
    Url(#[from] UrlError),
}

/// `raw` written the planner's one way: at most [`URL_MOST_BYTES`] as given, cleaned by `cleaner`
/// and made canonical, a private host refused unless `allow_private`.
///
/// # Errors
/// [`AddressError`]: it is none the planner writes.
pub(crate) fn write(
    raw: &str,
    allow_private: bool,
    cleaner: &dyn UrlCleaner,
) -> Result<NormalizedUrl, AddressError> {
    if raw.len() > URL_MOST_BYTES {
        return Err(AddressError::TooLong);
    }
    Ok(normalize(raw, allow_private, cleaner)?)
}

/// An address written one way, as a parent keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Addr {
    /// Where a child is asked.
    pub url: String,
    /// What the address is seen and collected by: equal for two ways of writing one page.
    pub identity: String,
    /// Its origin (`scheme://host[:port]`), as the writing gave it: a child's site.
    pub origin: String,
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
    /// `raw` written one way ([`write`]); none for an address that is not one to ask.
    pub(crate) fn of(&self, raw: &str) -> Option<Found> {
        let written = write(raw, self.allow_private, self.cleaner).ok()?;
        let parsed = Url::parse(&written.url).ok()?;
        Some(Found {
            addr: Addr {
                url: written.url,
                identity: written.identity,
                origin: written.origin,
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
