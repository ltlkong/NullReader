//! The parsers' seed as written (`parts.yaml`).

use std::collections::BTreeMap;

use serde::Deserialize;

/// The parts of a page a parser reads apart from its content (`parts.yaml`, [`crate::PageParts`]).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PartsSeed {
    /// What the page draws otherwise than its markup says, left out with all it holds (CSS
    /// selectors).
    pub drawn_otherwise: Vec<String>,
    pub frame: FrameSeed,
    pub dialogs: DialogsSeed,
    pub frame_lines: FrameLines,
    pub paging: PagingSeed,
}

/// The page's frame by the site's own marking (`parts.yaml` `frame`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrameSeed {
    /// Its navigation.
    pub navigation: Vec<String>,
    /// A footer wherever it stands.
    pub footer_anywhere: Vec<String>,
    /// A sidebar, the frame's when its text stands mostly in its links.
    pub sidebar: Vec<String>,
    /// A sidebar's text stands mostly in its links above this share of its characters.
    pub sidebar_link_share: f64,
    /// Sections: no footer nor banner inside one is the page's.
    pub sections: Vec<String>,
    /// A footer outside every section.
    pub footer: Vec<String>,
    /// A banner outside every section, the frame's when it shows no heading.
    pub banner: Vec<String>,
    /// A heading.
    pub headings: Vec<String>,
    /// An article or the main content.
    pub article_or_main: Vec<String>,
    /// A link.
    pub links: Vec<String>,
    /// A navigation that shows a heading is content when its shown links lead to another host above
    /// this share.
    pub off_site_share: f64,
}

/// The dialogs open over the page (`parts.yaml` `dialogs`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DialogsSeed {
    /// What a page names a dialog by (CSS selectors).
    pub selectors: Vec<String>,
    /// Elements drawn with no text, content though they hold none (CSS selectors).
    pub content: Vec<String>,
    /// What parts a page's title (a pattern).
    pub title_separators: String,
}

/// The lines of short links at the Markdown's ends (`parts.yaml` `frame_lines`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FrameLines {
    pub line_most_links: usize,
    pub link_most_characters: usize,
    pub link_most_words: usize,
    pub most_links: usize,
}

/// The labels of a link to a pager's next and previous page (`parts.yaml` `paging`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PagingSeed {
    pub next: BTreeMap<String, Vec<String>>,
    pub previous: BTreeMap<String, Vec<String>>,
}
