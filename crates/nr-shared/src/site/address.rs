//! How an address is read: as a request (its fragment aside), as a page of a site (its hash route
//! kept), and its host.

use url::Url;

/// Whether a fragment is a hash route (`!…`, `/…`).
pub fn is_hash_route(fragment: &str) -> bool {
    fragment.starts_with(['!', '/'])
}

/// The address `url` is asked at: without its fragment, which never leaves the browser. Two
/// requests are of one document when their request addresses are equal.
pub fn request_address(mut url: Url) -> Url {
    url.set_fragment(None);
    url
}

/// The address of the page `url` leads to: its fragment kept only when it is a hash route.
pub fn page_address(mut url: Url) -> Url {
    if !url.fragment().is_some_and(is_hash_route) {
        url.set_fragment(None);
    }
    url
}

/// Whether `host` is `domain` or a host under it (`docs.example.com` under `example.com`).
pub fn is_on_or_under(host: &str, domain: &str) -> bool {
    host.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

/// Whether `host` is a host below `domain`, not `domain` itself.
pub fn is_below(host: &str, domain: &str) -> bool {
    host != domain && is_on_or_under(host, domain)
}

/// The origin of `url`, `scheme://host[:port]`, as every site key is written. A task's own is its
/// normalized address's ([`super::NormalizedUrl::origin`]); this is for an address that holds only
/// a `Url`.
pub fn origin_of(url: &Url) -> String {
    url.origin().ascii_serialization()
}

/// A host without one leading `www.`.
pub fn bare_host(host: &str) -> &str {
    host.strip_prefix("www.").unwrap_or(host)
}

#[cfg(test)]
#[path = "../../tests/unit/site/address.rs"]
mod tests;
