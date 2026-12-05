//! The headers a browser identity sends with one request, in order.

use std::collections::BTreeSet;

use http::{HeaderName, HeaderValue};
use url::{Host, Url};

use crate::interfaces::bundle::BrowserIdentity;
use crate::interfaces::bundle::Hint;
use crate::interfaces::tool::{ClientHeaders, Requester, is_client_header};
use crate::interfaces::{NetError, ScrapeError};

/// Which hints follow which recorded header, in Chrome's order.
const AFTER: [(&str, &[Hint]); 2] = [
    ("sec-ch-ua-mobile", &[Hint::FullVersion, Hint::Arch]),
    (
        "sec-ch-ua-platform",
        &[
            Hint::PlatformVersion,
            Hint::Model,
            Hint::Bitness,
            Hint::Wow64,
            Hint::FullVersionList,
            Hint::FormFactors,
        ],
    ),
];

/// Offered to an origin that is not potentially trustworthy.
const INSECURE_ENCODINGS: &str = "gzip, deflate";

/// What a browser sends to a URL depends on its scheme and host.
struct Scheme {
    /// Potentially trustworthy (W3C Secure Contexts): `https`, or a loopback host.
    trustworthy: bool,
    /// HTTP/2 or later: only over `https`.
    multiplexed: bool,
}

impl Scheme {
    /// Of `url`; an address that does not parse is refused, saying why.
    fn of(url: &str) -> Result<Self, ScrapeError> {
        let url = Url::parse(url).map_err(|e| {
            ScrapeError::network(NetError::Request, format!("{url:?} is no address: {e}"))
        })?;
        let https = matches!(url.scheme(), "https" | "wss");
        let loopback = match url.host() {
            Some(Host::Domain(domain)) => {
                let domain = domain.trim_end_matches('.');
                domain == "localhost" || domain.ends_with(".localhost")
            }
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            None => false,
        };
        Ok(Self {
            trustworthy: https || loopback,
            multiplexed: https,
        })
    }

    /// Whether a browser sends a header of this name at all.
    fn sends(&self, name: &str) -> bool {
        if name.starts_with("sec-ch-ua") || name.starts_with("sec-fetch-") {
            return self.trustworthy;
        }
        name != "priority" || self.multiplexed
    }
}

/// The identity's headers for a request of `requester`'s to `url`, with the `hints` its origin
/// asked for.
pub(super) fn compose(
    identity: &BrowserIdentity,
    requester: Requester,
    url: &str,
    hints: &BTreeSet<Hint>,
) -> Result<ClientHeaders, ScrapeError> {
    let unfit = |what: String| ScrapeError::engine("the identity's headers", what);
    let scheme = Scheme::of(url)?;
    let mut out = Vec::with_capacity(identity.headers.len() + hints.len());
    for (name, value) in &identity.headers {
        let header = HeaderName::from_bytes(name.as_bytes())
            .map_err(|_| unfit(format!("`{name}` is no header name")))?;
        if !scheme.sends(name) {
            continue;
        }
        let own = match requester {
            Requester::Navigation => name != "cookie",
            Requester::Page => is_client_header(&header),
        };
        let value = match name.as_str() {
            "accept-encoding" if !scheme.trustworthy => INSECURE_ENCODINGS,
            _ => value,
        };
        let value = if own {
            Some(
                HeaderValue::from_str(value)
                    .map_err(|_| unfit(format!("the value of `{name}` is no header value")))?,
            )
        } else {
            None
        };
        out.push((header, value));
        let following = AFTER.iter().find(|(after, _)| after == name);
        for hint in following.into_iter().flat_map(|(_, placed)| placed.iter()) {
            if hints.contains(hint) {
                let value = hint.value(identity).map_err(|_| {
                    unfit(format!(
                        "the hint `{}` makes no header value",
                        hint.header()
                    ))
                })?;
                out.push((HeaderName::from_static(hint.header()), Some(value)));
            }
        }
    }
    Ok(ClientHeaders(out))
}
