//! The [`Parser`] implementation.

use crate::parsers::helpers::page_json;
use crate::{Document, DocumentPage, Outputs, ParseError, Parser};
use async_trait::async_trait;
use nr_shared::model::{ContentKind, FormatSpec};

use crate::parsers::media::outputs::media;

/// JSON: the images, videos and audio the page names.
pub(crate) const MEDIA: FormatSpec = FormatSpec::new("media", "json", "application/json", true);

const OUTPUTS: &[FormatSpec] = &[MEDIA];

pub(crate) struct MediaParser;

#[async_trait]
impl Parser for MediaParser {
    fn name(&self) -> &'static str {
        "media"
    }

    fn accepts(&self) -> &'static [ContentKind] {
        crate::parsers::helpers::PAGE
    }

    fn outputs(&self) -> &'static [FormatSpec] {
        OUTPUTS
    }

    async fn convert(
        &self,
        _doc: Document,
        page: DocumentPage,
        out: Outputs,
    ) -> Result<(), ParseError> {
        page_json("media", &MEDIA, &page, out, |page, _stop| {
            Ok(media::of_page(page).to_json())
        })
        .await
    }
}
