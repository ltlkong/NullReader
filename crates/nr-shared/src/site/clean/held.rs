//! The URL cleaning rules a process holds ([`HeldCleaner`]).

use std::sync::Arc;

use arc_swap::ArcSwap;
use url::Url;

use super::{Refused, UrlCleanSeed, UrlCleaner, UrlRules};
use crate::seed::{self, HeldSet, LoadError, SeedStore, Take};

/// The URL cleaning rules a process cleans by: the kind's merged set, compiled.
#[derive(Debug, Clone)]
pub struct HeldCleaner {
    rules: Arc<ArcSwap<UrlRules>>,
}

impl HeldCleaner {
    /// The rules stored now, and the taker that replaces them whenever the kind changes (one of the
    /// process's seed takers, [`crate::seed::follow`]).
    ///
    /// # Errors
    /// [`LoadError`] when the store cannot be read, holds no set of the kind, or the sets do not
    /// check.
    pub async fn hold<S: SeedStore>(store: S) -> Result<(Self, Box<dyn Take>), LoadError> {
        let (rules, version) = seed::load::<UrlCleanSeed>(&store).await?;
        tracing::info!(
            providers = rules.len(),
            ?version,
            "URL cleaning rules loaded"
        );
        let cleaner = Self::new(rules);
        let into = cleaner.clone();
        let taker =
            HeldSet::<UrlCleanSeed, S>::new(store, version, move |rules| into.replace(rules));
        Ok((cleaner, Box::new(taker)))
    }

    /// Cleaning by `rules`.
    pub fn new(rules: UrlRules) -> Self {
        Self {
            rules: Arc::new(ArcSwap::from_pointee(rules)),
        }
    }

    /// Clean by `rules` from now on.
    pub fn replace(&self, rules: UrlRules) {
        self.rules.store(Arc::new(rules));
    }

    fn rules(&self) -> Arc<UrlRules> {
        self.rules.load_full()
    }
}

impl UrlCleaner for HeldCleaner {
    fn clean(&self, url: &Url) -> Result<Url, Refused> {
        self.rules().clean(url)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/site/clean/held.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/live/site/clean/held.rs"]
mod live;
