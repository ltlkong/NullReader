//! Site identity: turning a URL into stable keys.

#[cfg(feature = "server")]
mod address;
#[cfg(feature = "server")]
mod clean;
#[cfg(test)]
#[path = "../../tests/support/site/clean.rs"]
mod cleaners;
#[cfg(feature = "server")]
mod normalize;
#[cfg(feature = "server")]
mod registrable;

#[cfg(feature = "server")]
pub use address::{
    bare_host, is_below, is_hash_route, is_on_or_under, origin_of, page_address, request_address,
};
#[cfg(feature = "server")]
pub use clean::{
    HeldCleaner, NamedProvider, Provider, Refused, UrlCleanSeed, UrlCleaner, UrlRules,
};
#[cfg(test)]
pub use cleaners::{Drops, PassThrough, Refuses, base_dir, base_rules, rules_of};
#[cfg(feature = "server")]
pub use normalize::{NormalizedUrl, UrlError, is_private_target, normalize};
#[cfg(feature = "server")]
pub use registrable::{is_public_suffix, same_site, site, site_name};
