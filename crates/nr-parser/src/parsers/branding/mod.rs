//! The `branding` parser: what the site calls itself and what it looks like (its names, taglines,
//! colours, logo candidates and style), read off the requested page alone, nothing fetched, each
//! value with where it was read, none chosen.

mod declared;
mod head;
mod logos;
mod shape;
mod site_nodes;
mod style;

use async_trait::async_trait;
use doc_markdown::{Options, StyledPage};
use nr_shared::model::FormatSpec;

use self::head::Head;
use self::shape::BrandingPart;
use crate::parsers::page::{PAGE, page_json, page_of};
use crate::{Document, DocumentPage, Makes, OnePage, Outputs, ParseError, Parser};

/// JSON: what the site calls itself and what it looks like.
pub(crate) const BRANDING: FormatSpec =
    FormatSpec::new("branding", "json", "application/json", true);

const MAKES: &[Makes] = &[Makes {
    format: BRANDING,
    of: PAGE,
}];

pub(crate) struct BrandingParser;

#[async_trait]
impl Parser for BrandingParser {
    fn makes(&self) -> &'static [Makes] {
        MAKES
    }

    fn reads_looks(&self) -> bool {
        true
    }

    async fn convert(
        &self,
        doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let page = page_of(page)?;
        let pages = doc.pages;
        page_json("branding", &BRANDING, &page, out, move |page| {
            let (parsed, stop) = (page.parsed()?, page.stop());
            let leaving = pages.leaving_out(parsed.url());
            let mut one = leaving.page(parsed);
            let told = || stop.told();
            let options = Options {
                stop: Some(&told),
                ..Options::default()
            };
            // The look of the page with its frame: the notices alone are left out.
            let styled = StyledPage::read(parsed, &options, &mut one.notices())
                .map_err(|_stopped| ParseError::Canceled)?;
            stop.check()?;
            Ok(of_page(&styled, &one).to_json())
        })
        .await
    }
}

/// The branding of `styled`, its banner by `one`, its page side.
fn of_page(styled: &StyledPage<'_>, one: &OnePage<'_>) -> BrandingPart {
    let html = styled.html();
    let page = styled.page().url();
    let head = Head::read(styled.page());
    let blocks = site_nodes::blocks_of(html);
    let site_nodes = site_nodes::site_nodes(&blocks);
    let names = declared::names(&head, &site_nodes);
    let site_names = declared::site_names(&names);
    BrandingPart {
        taglines: declared::taglines(&head, &site_nodes),
        logos: logos::of_page(styled, one, page, &head, &site_nodes, &site_names),
        declared_colors: declared::colors(&head),
        names,
        style: style::of_page(styled, one.branding().most_listed),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/branding/mod.rs"]
mod tests;
