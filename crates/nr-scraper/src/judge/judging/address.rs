//! The reply besides its document: what a page's two addresses say, the one asked and the one it was finally served from.

use nr_shared::site::{UrlCleaner, bare_host, is_hash_route};
use url::Url;

use crate::judge::compile::Lists;

/// The path a page stands at on its site, a hash route included (`/#/a/b`, `/#!/a`), without
/// trailing slashes.
fn path_on_site(url: &Url) -> String {
    let path = url.path().trim_end_matches('/');
    match hash_route(url.fragment()) {
        Some(route) => format!("{path}/{route}").trim_end_matches('/').to_string(),
        None => path.to_string(),
    }
}

/// `#!/a`, `#!a` or `#/a` (up to a `?`): a route a script draws.
fn hash_route(fragment: Option<&str>) -> Option<&str> {
    let fragment = fragment.filter(|f| is_hash_route(f))?;
    let route = fragment.strip_prefix('!').unwrap_or(fragment);
    Some(
        route
            .trim_start_matches('/')
            .split('?')
            .next()
            .unwrap_or(""),
    )
}

fn host_of(url: &Url) -> &str {
    bare_host(url.host_str().unwrap_or(""))
}

/// The values of the query parameters that are not tracking ones, or why the cleaning rules refuse
/// the address.
fn query_values(url: &Url, cleaner: &dyn UrlCleaner) -> Result<Vec<String>, String> {
    let cleaned = cleaner
        .clean(url)
        .map_err(|refused| format!("{url}: {refused}"))?;
    Ok(cleaned
        .query_pairs()
        .filter(|(_, v)| !v.is_empty())
        .map(|(_, v)| v.into_owned())
        .collect())
}

/// A deeper address was answered with the same site's home page, keeping none of what the asked
/// address's query said.
pub(crate) fn sent_home(
    asked: &str,
    served: &str,
    cleaner: &dyn UrlCleaner,
) -> Result<bool, String> {
    let (Ok(asked), Ok(served)) = (Url::parse(asked), Url::parse(served)) else {
        return Ok(false);
    };
    if host_of(&asked) != host_of(&served)
        || path_on_site(&asked).is_empty()
        || !path_on_site(&served).is_empty()
    {
        return Ok(false);
    }
    let asked_values = query_values(&asked, cleaner)?;
    Ok(!query_values(&served, cleaner)?
        .iter()
        .any(|v| asked_values.contains(v)))
}

/// A word of a path that names a check.
fn names_check(word: &str, lists: &Lists) -> bool {
    !word.contains('-') && lists.check_path_words.is_match(word)
}

fn path_words(url: &Url) -> Vec<String> {
    path_on_site(url)
        .to_lowercase()
        .split(['/', '.', '_'])
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// A query value that is an address: the way back to the page asked.
fn carries_way_back(url: &Url) -> bool {
    url.query_pairs().any(|(_, v)| {
        let lower = v.to_ascii_lowercase();
        (lower.starts_with("http://") || lower.starts_with("https://")) && Url::parse(&v).is_ok()
    })
}

/// Sent off the page asked to a path that names a check, or kept on it with the way back in a
/// parameter and a check named outright.
pub(crate) fn check_address(asked: &str, served: &str, lists: &Lists) -> bool {
    let (Ok(asked), Ok(served)) = (Url::parse(asked), Url::parse(served)) else {
        return false;
    };
    let words = path_words(&served);
    if path_on_site(&asked) == path_on_site(&served) {
        return carries_way_back(&served)
            && words.iter().any(|w| lists.check_named_outright.is_match(w));
    }
    let asked_words = path_words(&asked);
    words
        .iter()
        .any(|w| !asked_words.contains(w) && names_check(w, lists))
}

/// Sent off the page asked to another address that carries the way back to it in a query value.
pub(crate) fn way_back(asked: &str, served: &str) -> bool {
    let (Ok(asked), Ok(served)) = (Url::parse(asked), Url::parse(served)) else {
        return false;
    };
    let at = |url: &Url| (host_of(url).to_string(), path_on_site(url));
    let page = at(&asked);
    if at(&served) == page {
        return false;
    }
    served.query_pairs().any(|(_, value)| {
        let lower = value.to_ascii_lowercase();
        let address = lower.starts_with("http://")
            || lower.starts_with("https://")
            || (value.starts_with('/') && !value.starts_with("//"));
        address && served.join(&value).is_ok_and(|back| at(&back) == page)
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/judging/address.rs"]
mod tests;
