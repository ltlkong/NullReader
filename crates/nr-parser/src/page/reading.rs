//! What the page parts say of one page a parser parsed, asked of its elements and its links.

use std::sync::Arc;

use html_markdown::{Element, ParsedPage};

use super::element::Viewed;
use super::parts::{self, FramePart, PageLink, PageParts, Paging, PartsReading};

/// The page parts' reading of one page.
pub struct PageReading<'p> {
    parts: Arc<PageParts>,
    reading: PartsReading<'p>,
}

impl std::fmt::Debug for PageReading<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageReading")
            .field("parts", &self.parts)
            .finish_non_exhaustive()
    }
}

impl<'p> PageReading<'p> {
    /// The reading of `page`.
    pub(super) fn new(parts: Arc<PageParts>, page: &'p ParsedPage) -> Self {
        Self {
            reading: parts.reading(page),
            parts,
        }
    }

    /// The part of the page's frame an element stands in, by the site's own marking.
    pub fn frame(&mut self, element: Element<'_>) -> Option<FramePart> {
        let viewed = Viewed {
            element,
            selectors: self.parts.selectors(),
        };
        self.reading.frame(viewed)
    }

    /// Whether the page draws an element otherwise than its markup says: left out with all it
    /// holds.
    pub fn drawn_otherwise(&self, element: Element<'_>) -> bool {
        parts::drawn_otherwise(Viewed {
            element,
            selectors: self.parts.selectors(),
        })
    }

    /// The page each of the page's links (in document order) leads to beside it, in their order.
    pub fn paging(&self, links: &[PageLink<'_>]) -> Vec<Option<Paging>> {
        self.parts.paging(links)
    }
}
