//! A task's country, chosen once at creation.

use std::net::Ipv4Addr;

use nr_shared::model::{CountryChoice, UrlPlace};
use nr_shared::site::{NormalizedUrl, site};

/// The country of a task for `url` whose request named `named` (none: it named none), and how it
/// was chosen.
pub(super) fn choose(
    url: &NormalizedUrl,
    named: Option<String>,
    serves: impl Fn(&str) -> bool,
    default: &str,
) -> (String, CountryChoice) {
    if let Some(named) = named {
        return (named, CountryChoice::Named);
    }
    match signs(&url.host, &url.path).find(|sign| serves(&sign.country)) {
        Some(Sign {
            country,
            place,
            written,
        }) => (
            country,
            CountryChoice::Url {
                place,
                written: written.to_string(),
            },
        ),
        None => (default.to_string(), CountryChoice::Default),
    }
}

/// A country a URL shows: its code, where, and what is written there.
struct Sign<'a> {
    country: String,
    place: UrlPlace,
    written: &'a str,
}

/// The countries the URL of `host` and `path` shows, strongest first; none for an IP host.
fn signs<'a>(host: &'a str, path: &'a str) -> impl Iterator<Item = Sign<'a>> {
    let host = host.strip_suffix('.').unwrap_or(host);
    let address = host.starts_with('[') || host.parse::<Ipv4Addr>().is_ok();
    let places = (!address).then(|| {
        // The public suffix ends the host: its last label is the host's.
        let top = host
            .rsplit('.')
            .next()
            .map(|l| (UrlPlace::TopLevelDomain, l));
        let below = host
            .strip_suffix(site(host))
            .and_then(|rest| rest.strip_suffix('.'))
            .unwrap_or_default();
        let labels = below
            .split('.')
            .filter(|l| !l.is_empty())
            .map(|l| (UrlPlace::Subdomain, l));
        let segment = path.split('/').nth(1).map(|s| (UrlPlace::Path, s));
        top.into_iter().chain(labels).chain(segment)
    });
    places.into_iter().flatten().filter_map(|(place, written)| {
        Some(Sign {
            country: country_of(written)?,
            place,
            written,
        })
    })
}

/// The country a label or a path segment names, its code upper case.
fn country_of(written: &str) -> Option<String> {
    let mut parts = written.trim().split(['-', '_']);
    let first = parts.next()?;
    let region = match (parts.next(), parts.next(), parts.next()) {
        (None, None, None) => first,
        (Some(region), None, None) if is_language(first) => region,
        (Some(script), Some(region), None) if is_language(first) && letters(script, 4) => region,
        _ => return None,
    };
    if !letters(region, 2) {
        return None;
    }
    let region = region.to_ascii_uppercase();
    // The United Kingdom's code is GB; `uk` is its country-code domain's.
    Some(if region == "UK" {
        "GB".to_string()
    } else {
        region
    })
}

/// `text` is `count` ASCII letters.
fn letters(text: &str, count: usize) -> bool {
    text.len() == count && text.bytes().all(|b| b.is_ascii_alphabetic())
}

/// `code` is a language's two-letter code (any case).
fn is_language(code: &str) -> bool {
    let &[a, b] = code.as_bytes() else {
        return false;
    };
    let code = [a.to_ascii_lowercase(), b.to_ascii_lowercase()];
    LANGUAGES.binary_search(&&code).is_ok()
}

/// The languages' two-letter codes, ISO 639-1, in order.
const LANGUAGES: &[&[u8; 2]] = &[
    b"aa", b"ab", b"ae", b"af", b"ak", b"am", b"an", b"ar", b"as", b"av", b"ay", b"az", b"ba",
    b"be", b"bg", b"bi", b"bm", b"bn", b"bo", b"br", b"bs", b"ca", b"ce", b"ch", b"co", b"cr",
    b"cs", b"cu", b"cv", b"cy", b"da", b"de", b"dv", b"dz", b"ee", b"el", b"en", b"eo", b"es",
    b"et", b"eu", b"fa", b"ff", b"fi", b"fj", b"fo", b"fr", b"fy", b"ga", b"gd", b"gl", b"gn",
    b"gu", b"gv", b"ha", b"he", b"hi", b"ho", b"hr", b"ht", b"hu", b"hy", b"hz", b"ia", b"id",
    b"ie", b"ig", b"ii", b"ik", b"io", b"is", b"it", b"iu", b"ja", b"jv", b"ka", b"kg", b"ki",
    b"kj", b"kk", b"kl", b"km", b"kn", b"ko", b"kr", b"ks", b"ku", b"kv", b"kw", b"ky", b"la",
    b"lb", b"lg", b"li", b"ln", b"lo", b"lt", b"lu", b"lv", b"mg", b"mh", b"mi", b"mk", b"ml",
    b"mn", b"mr", b"ms", b"mt", b"my", b"na", b"nb", b"nd", b"ne", b"ng", b"nl", b"nn", b"no",
    b"nr", b"nv", b"ny", b"oc", b"oj", b"om", b"or", b"os", b"pa", b"pi", b"pl", b"ps", b"pt",
    b"qu", b"rm", b"rn", b"ro", b"ru", b"rw", b"sa", b"sc", b"sd", b"se", b"sg", b"si", b"sk",
    b"sl", b"sm", b"sn", b"so", b"sq", b"sr", b"ss", b"st", b"su", b"sv", b"sw", b"ta", b"te",
    b"tg", b"th", b"ti", b"tk", b"tl", b"tn", b"to", b"tr", b"ts", b"tt", b"tw", b"ty", b"ug",
    b"uk", b"ur", b"uz", b"ve", b"vi", b"vo", b"wa", b"wo", b"xh", b"yi", b"yo", b"za", b"zh",
    b"zu",
];

#[cfg(test)]
#[path = "../../../tests/unit/services/requests/country.rs"]
mod tests;
