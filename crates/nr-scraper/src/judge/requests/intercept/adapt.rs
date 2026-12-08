//! The package behind the interception's filter lists, the only place in the judge that names it.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;

use adblock::Engine;
use adblock::filters::network::{NetworkFilterMask, NetworkFilterMaskHelper};
use adblock::lists::{FilterSet, ParseOptions, ParsedLine, RuleTypes, parse_filter};
use adblock::request::Request;
use adblock::url_parser::{ResolvesDomain, set_domain_resolver};
use nr_shared::site::{is_public_suffix, site};

use crate::judge::requests::RequestKind;

/// The package's work on one list, `compile`.
pub(crate) fn alone<T>(compile: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(compile)).map_err(|panic| {
        match (panic.downcast_ref::<&str>(), panic.downcast_ref::<String>()) {
            (Some(said), _) => format!("the filter list package failed on it: {said}"),
            (None, Some(said)) => format!("the filter list package failed on it: {said}"),
            (None, None) => "the filter list package failed on it, saying nothing readable".into(),
        }
    })
}

/// Request rules in the filter lists' syntax, compiled once and asked from memory, from any thread.
pub(crate) struct Rules {
    /// One a list (or the seed's own rules), each compiled on its own.
    engines: Vec<Engine>,
    /// The types of request a rule may block.
    types: NetworkFilterMask,
}

impl std::fmt::Debug for Rules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Rules")
            .field("lists", &self.engines.len())
            .finish_non_exhaustive()
    }
}

/// The lists' request rules only: no element hiding is read.
fn request_rules_only() -> ParseOptions {
    ParseOptions {
        rule_types: RuleTypes::NetworkOnly,
        ..ParseOptions::default()
    }
}

/// The types of request the rules of `text` may block.
fn blocked_types(text: &str) -> NetworkFilterMask {
    let mut types = NetworkFilterMask::empty();
    for line in text.lines() {
        if let Ok(ParsedLine::Network(filter)) = parse_filter(line, false, request_rules_only())
            && !filter.is_exception()
        {
            types |= filter.mask & NetworkFilterMask::FROM_ALL_TYPES;
            if types.contains(NetworkFilterMask::FROM_NETWORK_TYPES) {
                return NetworkFilterMask::FROM_ALL_TYPES;
            }
        }
    }
    types
}

/// A request as the rules match it.
pub(crate) struct Asked<'a> {
    pub url: &'a str,
    /// The request's host, in lower case.
    pub host: &'a str,
    /// The host of the document asking for it, in lower case (empty: not known).
    pub source_host: &'a str,
    /// Its type by the lists' names (`script`, `stylesheet`, `sub_frame`, `xhr`, ...).
    pub kind: &'static str,
    /// It goes to another site than the document asking for it.
    pub third_party: bool,
}

/// A request of `kind` (of the main frame: `main_frame`) as the lists name its type, and the mask of
/// the rules that may block it: the one place a request's kind is told the lists' way.
pub(super) fn listed(kind: RequestKind, main_frame: bool) -> (&'static str, NetworkFilterMask) {
    match kind {
        RequestKind::Document if main_frame => ("main_frame", NetworkFilterMask::FROM_DOCUMENT),
        RequestKind::Document => ("sub_frame", NetworkFilterMask::FROM_SUBDOCUMENT),
        RequestKind::Script => ("script", NetworkFilterMask::FROM_SCRIPT),
        RequestKind::Style => ("stylesheet", NetworkFilterMask::FROM_STYLESHEET),
        RequestKind::Image => ("image", NetworkFilterMask::FROM_IMAGE),
        RequestKind::Media | RequestKind::TextTrack => ("media", NetworkFilterMask::FROM_MEDIA),
        RequestKind::Font => ("font", NetworkFilterMask::FROM_FONT),
        RequestKind::Data => ("xhr", NetworkFilterMask::FROM_XMLHTTPREQUEST),
        RequestKind::Ping => ("ping", NetworkFilterMask::FROM_PING),
        RequestKind::Manifest
        | RequestKind::Prefetch
        | RequestKind::Socket
        | RequestKind::Other => ("other", NetworkFilterMask::FROM_OTHER),
    }
}

impl Rules {
    /// No rule: matches nothing.
    pub(super) fn empty() -> Self {
        Self {
            engines: Vec::new(),
            types: NetworkFilterMask::empty(),
        }
    }

    /// The request rules of `text`, a list's whole text or rules one a line, compiled on their own.
    pub(super) fn compile(text: &str) -> Result<Self, String> {
        resolve_sites();
        alone(|| {
            let mut set = FilterSet::new(false);
            set.add_filter_list(text.to_string(), request_rules_only());
            Self {
                engines: vec![Engine::new_with_filter_set(set)],
                types: blocked_types(text),
            }
        })
    }

    /// These rules and `other`'s: a request either blocks is blocked.
    pub(super) fn with(mut self, other: Rules) -> Self {
        self.engines.extend(other.engines);
        self.types |= other.types;
        self
    }

    /// Whether a rule may block a request of `kind` (of the main frame: `main_frame`).
    pub(super) fn may_block(&self, kind: RequestKind, main_frame: bool) -> bool {
        self.types.intersects(listed(kind, main_frame).1)
    }

    /// Whether a rule blocks the request, the rules' exceptions honoured.
    pub(super) fn matches(&self, asked: &Asked<'_>) -> bool {
        if self.engines.is_empty() {
            return false;
        }
        let request = Request::preparsed(
            asked.url,
            asked.host,
            asked.source_host,
            asked.kind,
            asked.third_party,
            "GET",
        );
        self.engines
            .iter()
            .any(|engine| engine.check_network_request(&request).should_block())
    }

    /// What is wrong with `text` as a rule of the seed's own, or `None` when it is one.
    pub(super) fn problem(text: &str) -> Option<&'static str> {
        if text.is_empty() || text.chars().any(char::is_whitespace) {
            return Some("one rule, written without spaces");
        }
        let Ok(ParsedLine::Network(filter)) = parse_filter(text, false, request_rules_only())
        else {
            return Some("not a request rule in the filter lists' syntax");
        };
        if filter.is_exception() || filter.is_badfilter() {
            return Some("an exception, which blocks nothing");
        }
        if filter.is_csp() || filter.is_redirect() || filter.is_removeparam() {
            return Some("rewrites a request instead of blocking it");
        }
        if filter.opt_domains.is_some() || filter.opt_not_domains.is_some() {
            return Some(
                "names the sites it holds on: a rule names a vendor's requests on any site",
            );
        }
        if filter.mask.contains(NetworkFilterMask::FROM_NETWORK_TYPES) {
            return Some(
                "names no type of request ($script, $stylesheet, $image ...): it would take any",
            );
        }
        None
    }
}

/// The package finds a request's site, and its document's, by `nr_shared::site::site`.
fn resolve_sites() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Set once in the process, here alone.
        let _ = set_domain_resolver(Box::new(Sites));
    });
}

/// Sites as `nr_shared::site` tells them (an address is its own site).
struct Sites;

impl ResolvesDomain for Sites {
    fn get_host_domain(&self, host: &str) -> (usize, usize) {
        if host.is_empty() {
            return (0, 0);
        }
        let domain = site(host);
        (host.len() - domain.len(), host.len())
    }

    fn is_public_suffix(&self, domain: &str) -> bool {
        is_public_suffix(domain)
    }
}
