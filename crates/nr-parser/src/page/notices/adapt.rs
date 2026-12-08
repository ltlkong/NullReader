//! The only place that names `adblock` (Brave's adblock-rust), which reads EasyList syntax.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;

use adblock::Engine;
use adblock::filters::cosmetic::{CosmeticFilterMask, CosmeticFilterOperator};
use adblock::lists::{FilterSet, ParseOptions, ParsedLine, RuleTypes, parse_filter};
use adblock::url_parser::{ResolvesDomain, set_domain_resolver};
use nr_shared::site::{is_public_suffix, site};

/// The package's work on one list, `compile`.
pub(super) fn alone<T>(compile: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(compile)).map_err(|panic| {
        match (panic.downcast_ref::<&str>(), panic.downcast_ref::<String>()) {
            (Some(said), _) => format!("the filter list package failed on it: {said}"),
            (None, Some(said)) => format!("the filter list package failed on it: {said}"),
            (None, None) => "the filter list package failed on it, saying nothing readable".into(),
        }
    })
}

/// The lists' element-hiding rules only: no request rule is read.
fn hiding_rules_only() -> ParseOptions {
    ParseOptions {
        rule_types: RuleTypes::CosmeticOnly,
        ..ParseOptions::default()
    }
}

/// Element-hiding rules in the filter lists' syntax, compiled once and asked from memory, from any
/// thread.
pub(super) struct Hiding {
    /// One a list, each compiled on its own.
    engines: Vec<Engine>,
}

impl std::fmt::Debug for Hiding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hiding")
            .field("lists", &self.engines.len())
            .finish()
    }
}

/// What the rules named by class and id are asked with on one page.
#[derive(Debug, Default)]
pub(super) struct PageHiding {
    /// What each list's exceptions lift on the page, in the order of the lists.
    lifted: Vec<Lifted>,
}

/// One of a list's element-hiding rules or exceptions, as the package reads it.
#[derive(Debug)]
pub(super) struct Rule {
    /// Its selector, when it is one plain CSS selector (none: a procedural one).
    pub css: Option<String>,
    /// Whether it hides what its selector selects: no exception, no script put in and no other
    /// action.
    pub hides: bool,
}

/// What one list's exceptions lift on a page.
#[derive(Debug, Default)]
struct Lifted {
    /// The class and id selectors an exception lifts on the page.
    exceptions: HashSet<String>,
    /// The list lifts every generic rule of its own on the page.
    generic: bool,
}

/// Where a page with no address is asked of the lists (`adblock` reads a page's rules by its
/// address alone): at `invalid`, a name kept from every real host (RFC 6761), so no site's rule
/// names it and the generic rules alone are in force.
const NO_HOST: &str = "http://invalid/";

impl Hiding {
    /// No rule: hides nothing.
    pub(super) fn empty() -> Self {
        Self {
            engines: Vec::new(),
        }
    }

    /// The element-hiding rules of `text`, a list's whole text, compiled on their own.
    pub(super) fn compile(text: &str) -> Result<(Self, Vec<Rule>), String> {
        resolve_sites();
        alone(|| {
            let rules = text
                .lines()
                .filter_map(
                    |line| match parse_filter(line, false, hiding_rules_only()) {
                        Ok(ParsedLine::Cosmetic(rule)) => Some(rule),
                        _ => None,
                    },
                )
                .map(|rule| Rule {
                    hides: rule.action.is_none()
                        && !rule.mask.intersects(
                            CosmeticFilterMask::UNHIDE | CosmeticFilterMask::SCRIPT_INJECT,
                        ),
                    css: match rule.selector.as_slice() {
                        [CosmeticFilterOperator::CssSelector(css)] => Some(css.clone()),
                        _ => None,
                    },
                })
                .collect();
            let mut set = FilterSet::new(false);
            set.add_filter_list(text.to_string(), hiding_rules_only());
            let hiding = Self {
                engines: vec![Engine::new_with_filter_set(set)],
            };
            (hiding, rules)
        })
    }

    /// These rules and `other`'s: what either hides is hidden.
    pub(super) fn with(mut self, other: Hiding) -> Self {
        self.engines.extend(other.engines);
        self
    }

    /// What the rules hide on the page at `url`; on a page with no address, what their generic
    /// rules hide alone ([`NO_HOST`]).
    pub(super) fn page(&self, url: Option<&str>) -> (Vec<String>, PageHiding) {
        let url = url.unwrap_or(NO_HOST);
        let mut selectors = Vec::new();
        let mut page = PageHiding::default();
        let mut seen = HashSet::new();
        for engine in &self.engines {
            let found = engine.url_cosmetic_resources(url);
            selectors.extend(
                found
                    .hide_selectors
                    .into_iter()
                    .filter(|selector| seen.insert(selector.clone())),
            );
            page.lifted.push(Lifted {
                exceptions: found.exceptions,
                generic: found.generichide,
            });
        }
        (selectors, page)
    }

    /// The selectors of the rules named by an element's classes and id on a page.
    pub(super) fn named_by<'a>(
        &self,
        page: &PageHiding,
        classes: impl IntoIterator<Item = &'a str>,
        id: Option<&'a str>,
    ) -> Vec<String> {
        let classes: Vec<&str> = classes.into_iter().collect();
        let mut seen = HashSet::new();
        self.engines
            .iter()
            .zip(&page.lifted)
            .filter(|(_, lifted)| !lifted.generic)
            .flat_map(|(engine, lifted)| {
                engine.hidden_class_id_selectors(classes.iter().copied(), id, &lifted.exceptions)
            })
            .filter(|selector| seen.insert(selector.clone()))
            .collect()
    }
}

/// The package finds a page's site by `nr_shared::site::site`: it is built without one of its own.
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
