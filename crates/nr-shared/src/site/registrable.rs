//! What site an address is of, as a browser tells sites apart.

use std::net::Ipv4Addr;

use url::Url;

/// A host's site: its registrable domain by the public suffix list, or the host itself when it has
/// none.
pub fn site(host: &str) -> &str {
    // The list's default rule takes any last label for a suffix, an address's last number too.
    if host.starts_with('[') || host.parse::<Ipv4Addr>().is_ok() {
        return host;
    }
    psl::domain_str(host).unwrap_or(host)
}

/// A host's site without its public suffix (`media-amazon` of `m.media-amazon.com`); the whole
/// host when it has no registrable domain, an address too.
pub fn site_name(host: &str) -> &str {
    let site = site(host);
    if site == host && psl::domain_str(host).is_none() {
        return site;
    }
    psl::suffix_str(site)
        .and_then(|suffix| site.strip_suffix(suffix))
        .and_then(|name| name.strip_suffix('.'))
        .unwrap_or(site)
}

/// Whether `host` is itself a public suffix (`co.uk`), with no registrable domain; an address is
/// none.
pub fn is_public_suffix(host: &str) -> bool {
    site(host) == host && psl::domain_str(host).is_none()
}

/// Whether two addresses are of the same site as a browser tells sites apart.
pub fn same_site(one: &Url, other: &Url) -> bool {
    match (one.host_str(), other.host_str()) {
        (Some(a), Some(b)) => one.scheme() == other.scheme() && site(a) == site(b),
        _ => false,
    }
}
