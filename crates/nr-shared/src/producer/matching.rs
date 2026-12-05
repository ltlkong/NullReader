//! Who makes which requested format, decided from declarations alone.

use serde::{Deserialize, Serialize};

use super::Declaration;
use crate::model::{ContentKind, Format};

/// Requested formats the scraper stores itself, and the conversions the rest need, by the kind the
/// step's file comes as.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    /// The requested formats the scraper outputs and stores itself.
    pub own: Vec<Format>,
    /// The parsers' shares: each parser, the kind of file it is handed and what it makes of it.
    pub conversions: Vec<Conversion>,
}

/// One parser's share of a step, should its file come of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversion {
    /// The parser type, as it registered.
    pub parser: String,
    /// The kind of the step's file it is handed.
    #[serde(rename = "kind")]
    pub content: ContentKind,
    /// The requested formats it makes from that file.
    pub formats: Vec<Format>,
}

impl Assignment {
    /// The parsers' shares when the step's file came as `kind`: the parses its win sets.
    pub fn of_kind<'a>(&'a self, kind: &'a ContentKind) -> impl Iterator<Item = &'a Conversion> {
        self.conversions.iter().filter(move |c| c.content == *kind)
    }

    /// Every requested format, each once: those the scraper stores and those a parser makes of some
    /// kind.
    pub fn formats(&self) -> Vec<Format> {
        let mut formats = self.own.clone();
        for format in self.conversions.iter().flat_map(|c| &c.formats) {
            if !formats.contains(format) {
                formats.push(format.clone());
            }
        }
        formats
    }
}

/// Whether `parser`'s output `format` can be made on a step of `scraper`.
pub(crate) fn made_on(scraper: &Declaration, parser: &Declaration, format: &Format) -> bool {
    scraper
        .kinds()
        .iter()
        .any(|kind| parser.makes(kind, format))
}

/// Can a step on `scraper` deliver `format`, given the registered parsers.
pub fn serves<'a>(
    scraper: &Declaration,
    parsers: impl IntoIterator<Item = &'a Declaration>,
    format: &Format,
) -> bool {
    scraper.outputs(format) || parsers.into_iter().any(|p| made_on(scraper, p, format))
}

/// Divide the requested formats of a step on `scraper` between the scraper and the registered
/// `parsers`, for each kind the scraper may output.
///
/// # Errors
/// The first requested format that neither the scraper outputs nor any of `parsers` makes of a kind
/// the scraper may output.
pub fn assign(
    requested: &[Format],
    scraper: &Declaration,
    parsers: &[(&str, &Declaration)],
) -> Result<Assignment, Format> {
    let mut work = Assignment::default();
    for format in requested {
        if scraper.outputs(format) {
            if !work.own.contains(format) {
                work.own.push(format.clone());
            }
            continue;
        }
        if work.conversions.iter().any(|c| c.formats.contains(format)) {
            continue;
        }
        let mut made = false;
        for kind in scraper.kinds() {
            let chosen = work.conversions.iter_mut().find(|c| {
                c.content == *kind
                    && parsers
                        .iter()
                        .any(|(name, p)| *name == c.parser && p.makes(kind, format))
            });
            if let Some(conversion) = chosen {
                conversion.formats.push(format.clone());
                made = true;
                continue;
            }
            if let Some((name, _)) = parsers.iter().find(|(_, p)| p.makes(kind, format)) {
                work.conversions.push(Conversion {
                    parser: (*name).to_string(),
                    content: kind.clone(),
                    formats: vec![format.clone()],
                });
                made = true;
            }
        }
        if !made {
            return Err(format.clone());
        }
    }
    Ok(work)
}

#[cfg(test)]
#[path = "../../tests/unit/producer/matching.rs"]
mod tests;
