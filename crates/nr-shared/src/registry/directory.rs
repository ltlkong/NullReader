use std::collections::{BTreeMap, HashMap};

use super::{Needs, Registration};
use crate::model::{EngineClass, Feature, Format, FormatSpec, ScraperKind, WarmKey};
use crate::producer::{Assignment, Declaration, matching};

/// Point-in-time view of who is alive and what they declare.
#[derive(Debug, Default, Clone)]
pub struct Snapshot {
    /// One declaration per scraper kind with at least one live instance, by kind name.
    pub scrapers: BTreeMap<ScraperKind, Declaration>,
    /// Parser type name -> its declaration.
    pub parsers: BTreeMap<String, RegisteredParser>,
    /// Origin -> the warm states scraper instances hold on it.
    pub warm: HashMap<String, Vec<WarmPage>>,
    /// Scraper kind -> the steps its live instances can take now, added up.
    pub free: HashMap<ScraperKind, u32>,
}

/// A parser type with at least one live instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredParser {
    /// What the parser type accepts and outputs.
    pub declaration: Declaration,
}

/// A warm state a scraper instance holds on an origin.
#[derive(Debug, Clone, PartialEq)]
pub struct WarmPage {
    /// The kind the instance registered as.
    pub scraper: ScraperKind,
    /// The warm state: its origin and exit.
    pub key: WarmKey,
    /// The id of the instance that holds it ([`crate::config::instance_id`]).
    pub instance: String,
    /// Free job slots on that instance when it last reported.
    pub free: u32,
}

impl Snapshot {
    pub(super) fn build(registrations: Vec<Registration>) -> Self {
        let mut snap = Snapshot::default();
        for reg in registrations {
            match reg {
                Registration::Scraper {
                    instance,
                    scraper: kind,
                    declaration,
                    status,
                } => {
                    let free = status.capacity.saturating_sub(status.active);
                    for key in status.warm {
                        snap.warm
                            .entry(key.origin.clone())
                            .or_default()
                            .push(WarmPage {
                                scraper: kind.clone(),
                                key,
                                instance: instance.clone(),
                                free,
                            });
                    }
                    *snap.free.entry(kind.clone()).or_default() += free;
                    snap.scrapers.insert(kind, declaration);
                }
                Registration::Parser {
                    parser,
                    declaration,
                    ..
                } => {
                    snap.parsers
                        .entry(parser)
                        .or_insert(RegisteredParser { declaration });
                }
            }
        }
        snap
    }

    /// The registered parsers' declarations, by name.
    pub fn parser_declarations(&self) -> Vec<(&str, &Declaration)> {
        self.parsers
            .iter()
            .map(|(name, p)| (name.as_str(), &p.declaration))
            .collect()
    }

    /// The class a registered scraper kind declared.
    pub fn class_of(&self, kind: &ScraperKind) -> Option<EngineClass> {
        self.scrapers.get(kind)?.class()
    }

    /// Can a step on `kind` deliver `format` (`producer::matching`)?
    pub fn serves(&self, kind: &ScraperKind, format: &Format) -> bool {
        self.scrapers.get(kind).is_some_and(|scraper| {
            matching::serves(
                scraper,
                self.parsers.values().map(|p| &p.declaration),
                format,
            )
        })
    }

    /// The formats a caller can request right now.
    pub fn formats(&self) -> Vec<FormatSpec> {
        let mut out: BTreeMap<&Format, &FormatSpec> = BTreeMap::new();
        for scraper in self.scrapers.values() {
            let made = self.parsers.values().flat_map(|p| {
                p.declaration
                    .outputs
                    .iter()
                    .filter(move |spec| matching::made_on(scraper, &p.declaration, &spec.format))
            });
            for spec in scraper.outputs.iter().chain(made) {
                out.entry(&spec.format).or_insert(spec);
            }
        }
        out.into_values().cloned().collect()
    }

    /// Can this kind serve a task with these needs.
    pub fn kind_supports(&self, kind: &ScraperKind, needs: Needs<'_>) -> bool {
        self.scrapers.get(kind).is_some_and(|scraper| {
            needs
                .features
                .iter()
                .all(|f| scraper.features().contains(f))
                && needs.verbs.iter().all(|v| scraper.acts().contains(v))
                && needs.formats.iter().all(|f| self.serves(kind, f))
        })
    }

    /// Who makes each of `requested` on a step of `kind`.
    ///
    /// # Errors
    /// The first of `requested` that nothing makes on a step of `kind`, or the first of `requested`
    /// at all when `kind` is not registered.
    pub fn assign(&self, kind: &ScraperKind, requested: &[Format]) -> Result<Assignment, Format> {
        let Some(scraper) = self.scrapers.get(kind) else {
            return match requested.first() {
                Some(f) => Err(f.clone()),
                None => Ok(Assignment::default()),
            };
        };
        matching::assign(requested, scraper, &self.parser_declarations())
    }

    /// The warm states of `kind` on `origin` held by instances with a free slot, the least loaded
    /// instance's first.
    pub fn warm_on(&self, origin: &str, kind: &ScraperKind) -> Vec<&WarmPage> {
        let mut pages: Vec<&WarmPage> = self
            .warm
            .get(origin)
            .into_iter()
            .flatten()
            .filter(|page| page.scraper == *kind && page.free > 0)
            .collect();
        pages.sort_by_key(|p| std::cmp::Reverse(p.free));
        pages
    }

    /// Whether `kind` declared `feature`.
    pub fn kind_accepts(&self, kind: &ScraperKind, feature: Feature) -> bool {
        self.scrapers
            .get(kind)
            .is_some_and(|d| d.features().contains(&feature))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/registry/directory.rs"]
mod tests;

#[cfg(test)]
#[path = "../../tests/support/registry/directory.rs"]
mod kinds_of;
