//! The [`Parser`] implementation.

use async_trait::async_trait;
use html_markdown::{Element, LeaveOut, Options, Reason, StyledPage};
use nr_shared::model::{ContentKind, FormatSpec};

use crate::parsers::branding::outputs::branding;
use crate::parsers::helpers::page_json;
use crate::{Document, DocumentPage, Outputs, PageCaller, ParseError, Parser};

/// JSON: what the site calls itself and what it looks like.
pub(crate) const BRANDING: FormatSpec =
    FormatSpec::new("branding", "json", "application/json", true);

const OUTPUTS: &[FormatSpec] = &[BRANDING];

pub(crate) struct BrandingParser;

#[async_trait]
impl Parser for BrandingParser {
    fn name(&self) -> &'static str {
        "branding"
    }

    fn accepts(&self) -> &'static [ContentKind] {
        crate::parsers::helpers::PAGE
    }

    fn outputs(&self) -> &'static [FormatSpec] {
        OUTPUTS
    }

    fn reads_looks(&self) -> bool {
        true
    }

    async fn convert(
        &self,
        doc: Document,
        page: DocumentPage,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let pages = doc.pages;
        page_json("branding", &BRANDING, &page, out, move |page, stop| {
            let leaving = pages.leaving_out(page.url());
            let selectors = leaving.selectors();
            let told = || stop.told();
            let options = Options {
                leave_out: Some(&selectors),
                stop: Some(&told),
                ..Options::default()
            };
            let styled = StyledPage::read(page, &options, &mut FrameShown(leaving.caller(page)))
                .map_err(|_stopped| ParseError::Canceled)?;
            stop.check()?;
            Ok(branding::of_page(&styled).to_json())
        })
        .await
    }
}

/// The page side's answer for each element, but for the page's frame.
struct FrameShown<'a>(PageCaller<'a>);

impl LeaveOut for FrameShown<'_> {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        self.0
            .leave_out(element)
            .filter(|reason| matches!(reason, Reason::Notice | Reason::DrawnOtherwise))
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/branding/services/dispatch/mod.rs"]
mod tests;
