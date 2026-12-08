//! The parsers, one module each.

mod branding;
mod feeds;
mod links;
mod markdown;
mod media;
mod page;
mod records;
mod selected;
mod sitemap;
mod tables;

use std::fmt;
use std::sync::Arc;

use nr_shared::model::Format;
use nr_shared::producer::Declaration;

use crate::{Document, DocumentPage, Outputs, ParseError, Parser};

/// A family of parsers, served as one parser.
#[derive(Clone)]
pub struct Parsers {
    name: &'static str,
    parsers: Arc<[Arc<dyn Parser>]>,
    declaration: Declaration,
}

impl fmt::Debug for Parsers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parsers")
            .field("name", &self.name)
            .field("declaration", &self.declaration)
            .finish_non_exhaustive()
    }
}

impl Parsers {
    /// Every parser of this crate, registered as `html`.
    pub fn all() -> Self {
        Self::of(
            "html",
            vec![
                Arc::new(markdown::MarkdownParser),
                Arc::new(records::RecordsParser),
                Arc::new(links::LinksParser),
                Arc::new(feeds::FeedsParser),
                Arc::new(media::MediaParser),
                Arc::new(tables::TablesParser),
                Arc::new(selected::SelectedParser),
                Arc::new(branding::BrandingParser),
                Arc::new(sitemap::SitemapParser),
            ],
        )
    }

    /// The parsers `parsers`, registered as `name`.
    pub(crate) fn of(name: &'static str, parsers: Vec<Arc<dyn Parser>>) -> Self {
        // A format a parser that reads how the page looks makes is declared as made so.
        let declaration = Declaration::parser(parsers.iter().flat_map(|parser| {
            let looks = parser.reads_looks();
            parser.makes().iter().flat_map(move |made| {
                let format = if looks {
                    made.format.clone().reading_looks()
                } else {
                    made.format.clone()
                };
                made.of
                    .iter()
                    .map(move |kind| (kind.clone(), vec![format.clone()]))
            })
        }));
        Self {
            name,
            parsers: parsers.into(),
            declaration,
        }
    }

    /// The name it registers by.
    pub(crate) fn name(&self) -> &'static str {
        self.name
    }

    /// What it registers: the kinds its parsers read, each with the formats they make of it.
    pub(crate) fn declaration(&self) -> &Declaration {
        &self.declaration
    }

    /// Convert `doc`, each format it asks made by the parser that makes it of its kind. The one
    /// place a file is told a page or not: a page's kind is read as a page, once for every parser
    /// that reads it; any other file goes to its parsers as its bytes alone.
    pub(crate) async fn convert(&self, doc: Document, out: Outputs) -> Result<(), ParseError> {
        let running: Vec<(&Arc<dyn Parser>, Vec<Format>)> = self
            .parsers
            .iter()
            .filter_map(|parser| {
                let formats: Vec<Format> = doc
                    .formats
                    .iter()
                    .filter(|format| {
                        parser.makes().iter().any(|made| {
                            &made.format.format == *format && made.of.contains(&doc.kind)
                        })
                    })
                    .cloned()
                    .collect();
                (!formats.is_empty()).then_some((parser, formats))
            })
            .collect();
        let looks = running.iter().any(|(parser, _)| parser.reads_looks());
        let page = page::PAGE
            .contains(&doc.kind)
            .then(|| DocumentPage::new(&doc, looks));
        let runs: Vec<_> = running
            .into_iter()
            .map(|(parser, formats)| {
                let doc = Document {
                    formats,
                    ..doc.clone()
                };
                parser.convert(doc, page.clone(), out.clone())
            })
            .collect();
        // Each parser holds its own handle on the sinks and the page.
        drop((out, page));
        futures::future::try_join_all(runs).await?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/parsers/mod.rs"]
mod tests;
