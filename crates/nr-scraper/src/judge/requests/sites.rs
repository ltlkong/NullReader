//! A page's own site: the judge's one recognition of it, for the request policy and readiness alike.

use std::net::IpAddr;
use std::sync::Arc;

use nr_shared::site::{is_on_or_under, site, site_name};
use url::Url;

use crate::judge::seed::InterceptionSeed;

/// What a document's own site is (`interception.yaml`): its registrable domain, its sister sites by
/// brand and the shared hosting domains. A page that loads the least sends only its own site's
/// requests (owner, 2026-12-06), and readiness judges each of its own site's requests by host and
/// path (owner, 2026-12-08).
#[derive(Debug, Clone)]
pub(crate) struct OwnSites {
    /// The fewest characters of a brand that finds its sister sites.
    sister_brand_characters: usize,
    /// The shared hosting domains: a host on one is no other site.
    shared_hosting: Arc<[String]>,
}

/// The brand of a site (a registrable domain, or a host with none): its first label, the whole of
/// a host of one label; an address has none.
fn brand(site: &str) -> Option<&str> {
    if site.starts_with('[') || site.parse::<IpAddr>().is_ok() {
        return None;
    }
    site.split('.').next().filter(|label| !label.is_empty())
}

impl OwnSites {
    /// The seed's `sister_brand_characters` and its `shared_hosting` domains, each a host name in
    /// lower case with why it is there.
    pub(crate) fn compile(seed: &InterceptionSeed) -> Result<Self, String> {
        let sister_brand_characters = match seed.sister_brand_characters {
            None => return Err("interception.yaml: no sister_brand_characters".into()),
            Some(0) => {
                return Err(
                    "interception.yaml: sister_brand_characters is at least 1 character".into(),
                );
            }
            Some(least) => least,
        };
        let mut shared_hosting = Vec::new();
        for item in &seed.shared_hosting {
            let domain = &item.domain;
            let at = format!("interception.yaml: shared hosting domain {domain:?}");
            let name = |label: &str| {
                !label.is_empty()
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            };
            if !domain.split('.').all(name) {
                return Err(format!("{at}: a domain is a host name in lower case"));
            }
            if item.why.trim().is_empty() {
                return Err(format!("{at}: a domain says `why` it is there"));
            }
            shared_hosting.push(domain.clone());
        }
        Ok(Self {
            sister_brand_characters,
            shared_hosting: shared_hosting.into(),
        })
    }

    /// Whether the request to `url` goes to another site than the document at `from` asking for it,
    /// or that document is not known. A sister site counts as the document's own: one whose
    /// registrable domain, its public suffix left out, holds the document's brand (the first label
    /// of its registrable domain: `amazon` of `www.amazon.co.uk` finds `m.media-amazon.com`), when
    /// the brand has at least `sister_brand_characters` characters; a shorter brand, or an address,
    /// is its own site's alone. An address with no host goes to no site.
    ///
    /// A host that is one of the seed's shared hosting domains, or under one, is no other site,
    /// whatever the document: such a domain serves sites' own files under names that hold no brand
    /// (`d1234.cloudfront.net`), and is often a public suffix itself, which `site` cannot see.
    ///
    /// The block lists' rules tell another site's requests apart as they always do
    /// ([`crate::judge::Listing::Named`]'s `other_site`); sister sites and shared hosting count only
    /// here.
    pub(crate) fn is_another_site(&self, url: &Url, from: Option<&Url>) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        if self
            .shared_hosting
            .iter()
            .any(|domain| is_on_or_under(host, domain))
        {
            return false;
        }
        let Some(source) = from.and_then(Url::host_str) else {
            return true;
        };
        let own = site(source);
        if site(host) == own {
            return false;
        }
        !brand(own).is_some_and(|brand| {
            brand.chars().count() >= self.sister_brand_characters && site_name(host).contains(brand)
        })
    }
}
