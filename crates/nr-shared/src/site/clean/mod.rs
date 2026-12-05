//! URL cleaning: tracking parameters and redirect wrappers removed by rules that are seed data
//! (kind `url-clean`, [`UrlCleanSeed`]).

mod compiled;
mod held;
mod rules;
mod seed;

use url::Url;

pub use compiled::UrlRules;
pub use held::HeldCleaner;
pub use rules::{NamedProvider, Provider};
pub use seed::UrlCleanSeed;

/// Takes out of a URL what does not address the document: the address cleaned, or why it cannot be.
pub trait UrlCleaner: Send + Sync + 'static {
    /// `url` with what does not address the document taken out.
    ///
    /// # Errors
    /// [`Refused`] when the rules cannot clean it.
    fn clean(&self, url: &Url) -> Result<Url, Refused>;
}

/// Why the rules refuse an address.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// The provider names the whole address (`completeProvider`).
    #[error(
        "the URL cleaning rules' provider {provider:?} names the whole address (completeProvider)"
    )]
    Complete {
        /// The provider's name.
        provider: String,
    },
    /// The provider takes the address as a redirect wrapper, and what it carries is no address.
    #[error(
        "the URL cleaning rules' provider {provider:?} takes the address as a redirect wrapper, but {why}"
    )]
    Redirection {
        /// The provider's name.
        provider: String,
        /// What is wrong with what the wrapper carries.
        why: String,
    },
    /// What the provider's raw rules leave of the address is no address.
    #[error(
        "the URL cleaning rules' provider {provider:?}: what its raw rules leave, {left:?}, is no address: {why}"
    )]
    RawRule {
        /// The provider's name.
        provider: String,
        /// What the raw rules left of the address.
        left: String,
        /// Why that is no address: the URL parser's reason.
        why: String,
    },
}

#[cfg(test)]
#[path = "../../../tests/unit/site/clean/mod.rs"]
mod tests;
