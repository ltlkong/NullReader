//! How an address is read as a page of a site: its hash route and its host.

use url::Url;

/// Whether a fragment is a hash route (`!…`, `/…`).
pub fn is_hash_route(fragment: &str) -> bool {
    fragment.starts_with(['!', '/'])
}

/// The address of the page `url` leads to.
pub fn page_address(mut url: Url) -> Url {
    if !url.fragment().is_some_and(is_hash_route) {
        url.set_fragment(None);
    }
    url
}

/// A host without one leading `www.`.
pub fn bare_host(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

#[cfg(test)]
#[path = "../../tests/unit/site/address.rs"]
mod tests;
