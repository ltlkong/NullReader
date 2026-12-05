//! Which addresses a crawl follows and a map lists: the scope set by `under` and
//! `include_subdomains`.

use nr_shared::site::bare_host;
use serde::{Deserialize, Serialize};
use url::Url;

/// A parent's scope as it stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Scope {
    /// The host its addresses are on: the start address's, then the one the start page replied at.
    pub host: String,
    pub include_subdomains: bool,
    /// Its path ([`path_of`]): an address is in it at the path or below.
    pub path: String,
    /// Whether the start page's links may still widen it.
    pub may_widen: bool,
    /// The directory it was widened to, as an address.
    pub widened_to: Option<String>,
}

impl Scope {
    /// The scope of a request starting at `start`, under `under` (none: the whole host).
    pub(crate) fn begin(start: &Url, under: Option<&Url>, include_subdomains: bool) -> Self {
        let own = path_of(start);
        let path = under.map_or("", path_of);
        Self {
            host: start.host_str().unwrap_or_default().to_owned(),
            include_subdomains,
            // A host's root is every address of it already: nothing is above it to widen to.
            may_widen: path == own && !path.is_empty(),
            path: path.to_owned(),
            widened_to: None,
        }
    }

    /// Whether `url` is on a host of the scope.
    pub(crate) fn is_on_host(&self, url: &Url) -> bool {
        let Some(host) = url.host_str() else {
            return false;
        };
        let scope = bare_host(&self.host);
        bare_host(host) == scope || (self.include_subdomains && is_below(host, scope))
    }

    /// Whether `url` is in the scope as it stands: on its host, at its path or below.
    pub(crate) fn is_in(&self, url: &Url) -> bool {
        self.is_on_host(url) && is_under(url.path(), &self.path)
    }

    /// Settles the scope once the start page replied at `landed`, the request having started at
    /// `start`.
    pub(crate) fn settle<'a>(
        &mut self,
        start: &Url,
        landed: &Url,
        links: impl IntoIterator<Item = &'a Url>,
    ) {
        landed
            .host_str()
            .unwrap_or_default()
            .clone_into(&mut self.host);
        if !self.may_widen {
            return;
        }
        self.may_widen = false;
        let on_host: Vec<&Url> = links
            .into_iter()
            .filter(|link| self.is_on_host(link))
            .collect();
        if let Some(path) = widened(start, &on_host) {
            self.widened_to = Some(format!("{}{path}/", landed.origin().ascii_serialization()));
            self.path = path;
        }
    }

    /// Closes a scope no start page settles (it failed, or is not read): it stays as the request
    /// wrote it.
    pub(crate) fn leave(&mut self) {
        self.may_widen = false;
    }
}

/// The path a scope is of an address.
pub(crate) fn path_of(url: &Url) -> &str {
    url.path().trim_end_matches('/')
}

/// Whether `path` is the scope path `scope` or below it, by whole segments.
pub(crate) fn is_under(path: &str, scope: &str) -> bool {
    path.strip_prefix(scope)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The scope path a level above `path`; none above a host's root.
fn parent_of(path: &str) -> Option<&str> {
    if path.is_empty() {
        return None;
    }
    Some(&path[..path.rfind('/').unwrap_or(0)])
}

/// The scope a start page widens to when the scope is the start address itself and the page links
/// to nothing below itself.
pub(crate) fn widened(start: &Url, links: &[&Url]) -> Option<String> {
    let own = path_of(start);
    let others: Vec<&str> = links
        .iter()
        .map(|link| link.path())
        .filter(|path| path.trim_end_matches('/') != own)
        .collect();
    let mut level = Some(own);
    while let Some(path) = level {
        if others.iter().any(|other| is_under(other, path)) {
            return (path != own).then(|| path.to_owned());
        }
        level = parent_of(path);
    }
    None
}

/// Why `under` is no scope a request starting at `start` may name, in the request's words.
pub(crate) fn problem(start: &Url, under: &Url) -> Option<String> {
    let host = Scope {
        host: start.host_str().unwrap_or_default().to_owned(),
        include_subdomains: false,
        path: String::new(),
        may_widen: false,
        widened_to: None,
    };
    if host.is_on_host(under) && is_under(start.path(), path_of(under)) {
        return None;
    }
    let origin = start.origin().ascii_serialization();
    let mut levels = Vec::new();
    let mut level = Some(path_of(start));
    while let Some(path) = level {
        levels.push(format!(
            "{origin}{}",
            if path.is_empty() { "/" } else { path }
        ));
        level = parent_of(path);
    }
    Some(format!(
        "under is the start address itself or a level above it (for {start}: {})",
        levels.join(", ")
    ))
}

/// Whether `host` is a host below `scope` (`docs.example.com` below `example.com`).
fn is_below(host: &str, scope: &str) -> bool {
    host.strip_suffix(scope)
        .is_some_and(|head| head.ends_with('.'))
}

#[cfg(test)]
#[path = "../../../tests/unit/services/scope/mod.rs"]
mod tests;
