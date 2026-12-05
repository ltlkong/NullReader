//! The parsers, one module each.

mod branding;
mod feeds;
mod helpers;
mod links;
mod markdown;
mod media;
mod records;
mod selected;
mod sitemap;
mod tables;

use std::fmt;
use std::sync::Arc;

use nr_shared::model::{ContentKind, Format};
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
        let declaration = Declaration::parser(parsers.iter().flat_map(|parser| {
            parser
                .accepts()
                .iter()
                .map(|kind| (kind.clone(), parser.outputs().to_vec()))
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

    /// Convert `doc`, a file of the kind `kind`.
    pub(crate) async fn convert(
        &self,
        kind: &ContentKind,
        doc: Document,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let running: Vec<(&Arc<dyn Parser>, Vec<Format>)> = self
            .parsers
            .iter()
            .filter(|parser| parser.accepts().contains(kind))
            .filter_map(|parser| {
                let formats: Vec<Format> = doc
                    .formats
                    .iter()
                    .filter(|format| parser.outputs().iter().any(|spec| &spec.format == *format))
                    .cloned()
                    .collect();
                (!formats.is_empty()).then_some((parser, formats))
            })
            .collect();
        // One page for every parser that reads it.
        let looks = running.iter().any(|(parser, _)| parser.reads_looks());
        let page = DocumentPage::new(&doc, looks);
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
