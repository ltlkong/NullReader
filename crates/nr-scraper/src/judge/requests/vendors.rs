//! Which of a live page's requests and scripts are an anti-bot vendor's, by the seed's vendors.

use regex::bytes::{RegexSet as BytesSet, RegexSetBuilder as BytesSetBuilder};
use regex::{RegexSet, RegexSetBuilder};
use url::Url;

use crate::judge::seed::{Vendor, VendorHost};

/// The seed's vendors as a page's requests are asked of them.
#[derive(Debug)]
pub(crate) struct Vendors {
    /// Hosts in lower case, each with the path it is limited to (`""`: all of it).
    hosts: Vec<(String, String)>,
    paths: RegexSet,
    /// Read over a script's bytes: the marks are ASCII, found whatever its encoding.
    scripts: BytesSet,
}

impl Vendors {
    pub(crate) fn compile(vendors: &[Vendor]) -> Result<Self, String> {
        let mut hosts = Vec::new();
        let mut paths = Vec::new();
        let mut scripts = Vec::new();
        for vendor in vendors {
            for host in &vendor.hosts {
                let (host, path) = match host {
                    VendorHost::Whole(host) => (host, ""),
                    VendorHost::Under { host, path } => (host, path.as_str()),
                };
                if host.is_empty() || host.bytes().any(|b| b.is_ascii_uppercase() || b == b'/') {
                    return Err(format!(
                        "vendor `{}`: host {host:?} is a host name in lower case",
                        vendor.id
                    ));
                }
                if !path.is_empty() && !path.starts_with('/') {
                    return Err(format!(
                        "vendor `{}`: a host's path {path:?} starts with `/`",
                        vendor.id
                    ));
                }
                hosts.push((host.clone(), path.to_string()));
            }
            paths.extend(vendor.paths.iter().cloned());
            scripts.extend(vendor.scripts.iter().cloned());
        }
        let paths = RegexSetBuilder::new(&paths)
            .build()
            .map_err(|e| format!("vendors.yaml: a vendor's path: {e}"))?;
        let scripts = BytesSetBuilder::new(&scripts)
            .unicode(false)
            .build()
            .map_err(|e| format!("vendors.yaml: a vendor's script mark: {e}"))?;
        Ok(Self {
            hosts,
            paths,
            scripts,
        })
    }

    /// Whether a request to `url` is an anti-bot vendor's: on one of its hosts, or on one of its
    /// paths.
    pub(crate) fn is_request(&self, url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        let host = host.to_ascii_lowercase();
        let path = url.path();
        self.hosts.iter().any(|(vendor, under)| {
            let on = host == *vendor
                || host
                    .strip_suffix(vendor.as_str())
                    .is_some_and(|rest| rest.ends_with('.'));
            on && path.starts_with(under.as_str())
        }) || self.paths.is_match(path)
    }

    /// Whether a script's text (`body`) is or holds an anti-bot vendor's script, by what it says of
    /// itself.
    pub(crate) fn is_script(&self, body: &[u8]) -> bool {
        self.scripts.is_match(body)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/requests/vendors.rs"]
mod tests;
