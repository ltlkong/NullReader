//! The rules compiled ([`UrlRules::compile`]), and an address cleaned by them
//! ([`UrlRules::clean`]).

use std::borrow::Cow;

use percent_encoding::percent_decode_str;
use regex::{Regex, RegexBuilder, RegexSet, RegexSetBuilder};
use url::Url;

use super::{NamedProvider, Refused, UrlCleaner};

/// How large a compiled pattern may grow.
const PATTERN_BYTES: usize = 256 << 20;

/// The URL cleaning rules, compiled: the providers in their order.
pub struct UrlRules {
    /// Every provider's `urlPattern`, by the provider's place.
    addresses: RegexSet,
    providers: Vec<Compiled>,
}

impl std::fmt::Debug for UrlRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UrlRules")
            .field("addresses", &self.addresses)
            .finish_non_exhaustive()
    }
}

/// One provider, compiled.
struct Compiled {
    name: String,
    complete: bool,
    exceptions: RegexSet,
    redirections: Vec<Regex>,
    raw: Vec<Regex>,
    /// `rules` and `referralMarketing`, one pattern a parameter's whole name matches.
    names: Option<Regex>,
}

/// What a provider did to an address.
enum Done {
    /// Nothing.
    Kept,
    /// Removed what its rules name.
    Cleaned(Url),
    /// Took it for a redirect wrapper: the address it carries.
    Unwrapped(Url),
}

fn pattern(text: &str) -> Result<Regex, regex::Error> {
    RegexBuilder::new(text)
        .case_insensitive(true)
        .size_limit(PATTERN_BYTES)
        .build()
}

fn patterns<'a>(texts: impl IntoIterator<Item = &'a str>) -> Result<RegexSet, regex::Error> {
    RegexSetBuilder::new(texts)
        .case_insensitive(true)
        .size_limit(PATTERN_BYTES)
        .build()
}

/// Each of a provider's `field` compiled.
fn each(field: &str, texts: &[String]) -> Result<Vec<Regex>, String> {
    texts
        .iter()
        .enumerate()
        .map(|(n, text)| pattern(text).map_err(|e| format!("{field}[{n}] {text:?}: {e}")))
        .collect()
}

impl Compiled {
    fn of(named: &NamedProvider) -> Result<Self, String> {
        let p = &named.provider;
        pattern(&p.url_pattern).map_err(|e| format!("urlPattern {:?}: {e}", p.url_pattern))?;
        each("exceptions", &p.exceptions)?;
        let exceptions = patterns(p.exceptions.iter().map(String::as_str))
            .map_err(|e| format!("exceptions: {e}"))?;
        let redirections = each("redirections", &p.redirections)?;
        if let Some((n, _)) = redirections
            .iter()
            .enumerate()
            .find(|(_, r)| r.captures_len() < 2)
        {
            return Err(format!(
                "redirections[{n}] {:?}: has no group for the address the wrapper carries",
                p.redirections[n]
            ));
        }
        let raw = each("rawRules", &p.raw_rules)?;
        each("rules", &p.rules)?;
        each("referralMarketing", &p.referral_marketing)?;
        let names: Vec<&String> = p.rules.iter().chain(&p.referral_marketing).collect();
        let names = if names.is_empty() {
            None
        } else {
            let whole = names
                .iter()
                .map(|n| format!("(?:{n})"))
                .collect::<Vec<_>>()
                .join("|");
            Some(
                pattern(&format!("^(?:{whole})$"))
                    .map_err(|e| format!("rules and referralMarketing together: {e}"))?,
            )
        };
        Ok(Self {
            name: named.name.clone(),
            complete: p.complete_provider,
            exceptions,
            redirections,
            raw,
            names,
        })
    }

    /// What the provider does to `url`, one of its addresses.
    fn apply(&self, url: &Url) -> Result<Done, Refused> {
        let text = url.as_str();
        if self.exceptions.is_match(text) {
            return Ok(Done::Kept);
        }
        if let Some(found) = self.redirections.iter().find_map(|r| r.captures(text)) {
            let carried = found.get(1).map(|m| m.as_str());
            return carried_address(carried)
                .map(Done::Unwrapped)
                .map_err(|why| Refused::Redirection {
                    provider: self.name.clone(),
                    why,
                });
        }
        if self.complete {
            return Err(Refused::Complete {
                provider: self.name.clone(),
            });
        }
        let mut left: Option<String> = None;
        for raw in &self.raw {
            let now = left.as_deref().unwrap_or(text);
            if let Cow::Owned(less) = raw.replace_all(now, "") {
                left = Some(less);
            }
        }
        let mut cleaned = match left {
            Some(left) => Some(Url::parse(&left).map_err(|e| Refused::RawRule {
                provider: self.name.clone(),
                left: left.clone(),
                why: e.to_string(),
            })?),
            None => None,
        };
        if let Some(names) = &self.names {
            let now = cleaned.as_ref().unwrap_or(url);
            let query = now.query().and_then(|q| without_named(q, names));
            let fragment = now.fragment().and_then(|f| without_named(f, names));
            if query.is_some() || fragment.is_some() {
                let out = cleaned.get_or_insert_with(|| url.clone());
                if let Some(query) = query {
                    out.set_query(query.as_deref());
                }
                if let Some(fragment) = fragment {
                    out.set_fragment(fragment.as_deref());
                }
            }
        }
        Ok(cleaned.map_or(Done::Kept, Done::Cleaned))
    }
}

/// The parameters of a query or a fragment (`a=1&b=2`) but those whose whole name `names` matches.
fn without_named(params: &str, names: &Regex) -> Option<Option<String>> {
    let named = |param: &str| {
        let name = param.split_once('=').map_or(param, |(name, _)| name);
        names.is_match(name) || {
            let decoded = decoded_name(name);
            decoded != name && names.is_match(&decoded)
        }
    };
    let mut removed = false;
    let kept: Vec<&str> = params
        .split('&')
        .filter(|param| {
            let gone = !param.is_empty() && named(param);
            removed |= gone;
            !gone
        })
        .collect();
    if !removed {
        return None;
    }
    Some(kept.iter().any(|p| !p.is_empty()).then(|| kept.join("&")))
}

/// A parameter's name as a form decodes it (`+` a space, `%xx` a byte).
fn decoded_name(name: &str) -> Cow<'_, str> {
    if !name.contains(['+', '%']) {
        return Cow::Borrowed(name);
    }
    let spaced = name.replace('+', " ");
    Cow::Owned(percent_decode_str(&spaced).decode_utf8_lossy().into_owned())
}

/// The address a redirect wrapper carries, from what its pattern's first group found.
fn carried_address(found: Option<&str>) -> Result<Url, String> {
    let Some(found) = found.filter(|f| !f.is_empty()) else {
        return Err("its pattern found no address in it".to_string());
    };
    let mut text = found.to_string();
    loop {
        match percent_decode_str(&text).decode_utf8() {
            Ok(Cow::Borrowed(_)) => break,
            Ok(Cow::Owned(decoded)) => text = decoded,
            Err(_) => return Err(format!("what it carries, {found:?}, is no UTF-8 decoded")),
        }
    }
    match Url::parse(&text) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => Ok(url),
        Ok(_) => Err(format!(
            "what it carries, {text:?}, is no http or https address"
        )),
        Err(e) => Err(format!("what it carries, {text:?}, is no address: {e}")),
    }
}

impl UrlRules {
    /// `providers` compiled, in their order.
    ///
    /// # Errors
    /// A message naming the provider, its field, the pattern's place in it and why the pattern does
    /// not compile, or a redirection that has no group.
    pub fn compile(providers: &[NamedProvider]) -> Result<Self, String> {
        let compiled = providers
            .iter()
            .map(|p| Compiled::of(p).map_err(|e| format!("provider {:?}: {e}", p.name)))
            .collect::<Result<Vec<_>, _>>()?;
        let addresses = patterns(providers.iter().map(|p| p.provider.url_pattern.as_str()))
            .map_err(|e| format!("the providers' urlPatterns together: {e}"))?;
        Ok(Self {
            addresses,
            providers: compiled,
        })
    }

    /// How many providers there are.
    pub fn len(&self) -> usize {
        self.providers.len()
    }

    /// Whether there are no providers.
    pub fn is_empty(&self) -> bool {
        self.providers.is_empty()
    }
}

impl UrlCleaner for UrlRules {
    /// Each provider whose `urlPattern` matches the address, in order, does what it does to it
    /// (`Compiled::apply`), the providers after it matched against what it left.
    fn clean(&self, url: &Url) -> Result<Url, Refused> {
        let mut address = url.clone();
        let mut wrappers: Vec<Url> = Vec::new();
        'address: loop {
            let mut theirs = self.addresses.matches(address.as_str());
            let mut next = 0;
            while let Some(n) = (next..self.providers.len()).find(|n| theirs.matched(*n)) {
                next = n + 1;
                let provider = &self.providers[n];
                match provider.apply(&address)? {
                    Done::Kept => {}
                    Done::Cleaned(cleaned) => {
                        address = cleaned;
                        theirs = self.addresses.matches(address.as_str());
                    }
                    Done::Unwrapped(carried) => {
                        if carried == address || wrappers.contains(&carried) {
                            return Err(Refused::Redirection {
                                provider: provider.name.clone(),
                                why: format!(
                                    "the address it carries, {carried}, was unwrapped before: \
                                     the redirections go round"
                                ),
                            });
                        }
                        wrappers.push(std::mem::replace(&mut address, carried));
                        continue 'address;
                    }
                }
            }
            return Ok(address);
        }
    }
}
