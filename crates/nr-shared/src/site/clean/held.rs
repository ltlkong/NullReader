//! The URL cleaning rules a process holds ([`HeldCleaner`]).

use url::Url;

use super::{Refused, UrlCleanSeed, UrlCleaner};
use crate::seed::{Held, LoadError, SeedStore, Take};

/// The URL cleaning rules a process cleans by: the kind's merged set, compiled.
#[derive(Debug, Clone)]
pub struct HeldCleaner(Held<UrlCleanSeed>);

impl HeldCleaner {
    /// The rules stored now, and the taker that replaces them whenever the kind changes (one of the
    /// process's seed takers, [`crate::seed::follow`]).
    ///
    /// # Errors
    /// [`LoadError`] when the store cannot be read, holds no set of the kind, or the sets do not
    /// check.
    pub async fn hold<S: SeedStore>(store: S) -> Result<(Self, Box<dyn Take>), LoadError> {
        let (rules, taker) = Held::hold(store).await?;
        Ok((Self(rules), taker))
    }
}

impl UrlCleaner for HeldCleaner {
    fn clean(&self, url: &Url) -> Result<Url, Refused> {
        self.0.now().clean(url)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/site/clean/held.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/live/site/clean/held.rs"]
mod live;
