use std::net::IpAddr;
use std::sync::LazyLock;

use url::{Host, ParseError, Url};
use urlnorm::{Options, UrlNormalizer};

use super::{Refused, UrlCleaner, is_hash_route};

/// Why a URL is not one to scrape.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum UrlError {
    /// It does not parse as a URL; the parser's reason.
    #[error("invalid url: {0}")]
    Invalid(String),
    /// It has no scheme: it is not an absolute URL.
    #[error("url has no scheme: an absolute http or https url is asked")]
    NoScheme,
    /// Its scheme, which is not http or https.
    #[error("unsupported scheme: {0}")]
    Scheme(String),
    /// It names no host.
    #[error("url has no host")]
    NoHost,
    /// Its host, which is in private address space or an internal name.
    #[error("host is not publicly routable: {0}")]
    PrivateHost(String),
    /// The URL cleaning rules refuse it.
    #[error("url refused")]
    Refused(#[from] Refused),
}

/// A URL made canonical for fetching, with the parts the site's keys and templates are read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedUrl {
    /// Canonical URL string.
    pub url: String,
    /// `scheme://host[:port]`
    pub origin: String,
    /// The host, as the URL parser gives it (lower case).
    pub host: String,
    /// The path, dot segments resolved and repeated slashes collapsed.
    pub path: String,
    /// Sorted, de-duplicated query parameter names.
    pub query_keys: Vec<String>,
    /// Equal for URLs that address the same document, a hash route's fragment kept.
    pub identity: String,
}

/// Produces the identity string.
static IDENTITY: LazyLock<UrlNormalizer> = LazyLock::new(|| {
    Options::default()
        .with_ignored_query_params(std::iter::empty::<&str>())
        .compile()
        .expect("an empty list of ignored parameters compiles")
});

/// Canonicalize a user-supplied URL: an absolute http or https one.
///
/// # Errors
/// [`UrlError::NoScheme`] when `input` has no scheme and [`UrlError::Invalid`] when it does not
/// parse otherwise.
pub fn normalize(
    input: &str,
    allow_private: bool,
    cleaner: &dyn UrlCleaner,
) -> Result<NormalizedUrl, UrlError> {
    let parsed = Url::parse(input.trim()).map_err(|e| match e {
        ParseError::RelativeUrlWithoutBase => UrlError::NoScheme,
        e => UrlError::Invalid(e.to_string()),
    })?;
    let mut url = cleaner.clean(&parsed)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(UrlError::Scheme(url.scheme().to_string()));
    }
    let host = url.host().ok_or(UrlError::NoHost)?.to_owned();
    if !allow_private && is_private(&host) {
        return Err(UrlError::PrivateHost(host.to_string()));
    }
    // Credentials in URLs are never part of a document's identity.
    let _ = url.set_username("");
    let _ = url.set_password(None);
    let route = url
        .fragment()
        .filter(|f| is_hash_route(f))
        .map(str::to_owned);
    url.set_fragment(None);

    let mut pairs: Vec<(String, String)> = url
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    pairs.sort();
    if pairs.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(pairs.iter());
    }

    if url.path().contains("//") {
        let mut collapsed = String::with_capacity(url.path().len());
        let mut prev_slash = false;
        for ch in url.path().chars() {
            if ch == '/' && prev_slash {
                continue;
            }
            prev_slash = ch == '/';
            collapsed.push(ch);
        }
        url.set_path(&collapsed);
    }

    let mut query_keys: Vec<String> = pairs.into_iter().map(|(k, _)| k).collect();
    query_keys.dedup();

    let mut identity = IDENTITY.compute_normalization_string(&url);
    if let Some(route) = &route {
        identity.push('#');
        identity.push_str(route);
        url.set_fragment(Some(route));
    }
    Ok(NormalizedUrl {
        origin: url.origin().ascii_serialization(),
        host: host.to_string(),
        path: url.path().to_string(),
        query_keys,
        identity,
        url: url.into(),
    })
}

/// The URL's host is in private address space or an internal name.
pub fn is_private_target(url: &str) -> bool {
    Url::parse(url)
        .ok()
        .and_then(|u| u.host().map(|h| h.to_owned()))
        .is_some_and(|host| is_private(&host))
}

#[expect(
    clippy::case_sensitive_file_extension_comparisons,
    reason = "a host's name as the URL parser gives it, lower case for a web address"
)]
fn is_private(host: &Host<String>) -> bool {
    match host {
        Host::Domain(d) => {
            let d = d.trim_end_matches('.');
            d == "localhost"
                || d.ends_with(".localhost")
                || d.ends_with(".local")
                || d.ends_with(".internal")
                || !d.contains('.')
        }
        Host::Ipv4(ip) => is_private_ip(IpAddr::V4(*ip)),
        Host::Ipv6(ip) => is_private_ip(IpAddr::V6(*ip)),
    }
}

fn is_private_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64 // CGNAT 100.64/10
        }
        IpAddr::V6(v6) => {
            v6.is_loopback()
                || v6.is_unspecified()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // unique local
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // link local
                || v6.to_ipv4_mapped().is_some_and(|v4| is_private_ip(IpAddr::V4(v4)))
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/site/normalize.rs"]
mod tests;
