//! Page parts a parser reads apart from content (`parts.yaml`).

mod dialogs;
mod frame;
mod paging;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use doc_markdown::{ElementId, ParsedPage, Selector};
use page_reading::collapsed;
use regex::Regex;

use self::frame::Framing;
pub(crate) use self::frame::is_banner;
use self::paging::PagingWords;
use super::element::Viewed;
use super::seed::{BrandingSeed, FrameLines, PartsSeed, RecordsSeed};

pub(crate) use self::paging::{PageLink, Paging};

/// One of the selectors of a page's parts, by its place among them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct PartSelector(usize);

impl PartSelector {
    /// Its place among the selectors ([`PageParts::selectors`]).
    pub(crate) fn index(self) -> usize {
        self.0
    }
}

const NAVIGATION: PartSelector = PartSelector(0);
const FOOTER_ANYWHERE: PartSelector = PartSelector(1);
const SIDEBAR: PartSelector = PartSelector(2);
const SECTIONS: PartSelector = PartSelector(3);
const FOOTER: PartSelector = PartSelector(4);
const BANNER: PartSelector = PartSelector(5);
const HEADINGS: PartSelector = PartSelector(6);
const ARTICLE_OR_MAIN: PartSelector = PartSelector(7);
const LINKS: PartSelector = PartSelector(8);
const DIALOGS: PartSelector = PartSelector(9);
const DIALOG_CONTENT: PartSelector = PartSelector(10);
/// What the page draws otherwise than its markup says (`drawn_otherwise`).
const DRAWN_OTHERWISE: PartSelector = PartSelector(11);

/// Where each selector is written, by its place.
const WRITTEN: [&str; 12] = [
    "parts.yaml: frame.navigation",
    "parts.yaml: frame.footer_anywhere",
    "parts.yaml: frame.sidebar",
    "parts.yaml: frame.sections",
    "parts.yaml: frame.footer",
    "parts.yaml: frame.banner",
    "parts.yaml: frame.headings",
    "parts.yaml: frame.article_or_main",
    "parts.yaml: frame.links",
    "parts.yaml: dialogs.selectors",
    "parts.yaml: dialogs.content",
    "parts.yaml: drawn_otherwise",
];

/// The page parts of the parsers' seed, compiled: what a parser asks a page's parts by.
#[derive(Debug)]
pub struct PageParts {
    /// The selectors by their places, each a selector list.
    selectors: Vec<Selector>,
    sidebar_link_share: f64,
    off_site_share: f64,
    title_separators: Regex,
    frame_lines: FrameLines,
    paging: PagingWords,
    records: RecordsSeed,
    branding: BrandingSeed,
}

impl PageParts {
    /// The parts `seed` writes, checked.
    pub(crate) fn compile(seed: PartsSeed) -> Result<Self, String> {
        let PartsSeed {
            drawn_otherwise,
            frame,
            dialogs,
            frame_lines,
            paging,
            records,
            branding,
        } = seed;
        let written = [
            frame.navigation.join(", "),
            frame.footer_anywhere.join(", "),
            frame.sidebar.join(", "),
            frame.sections.join(", "),
            frame.footer.join(", "),
            frame.banner.join(", "),
            frame.headings.join(", "),
            frame.article_or_main.join(", "),
            frame.links.join(", "),
            dialogs.selectors.join(", "),
            dialogs.content.join(", "),
            drawn_otherwise.join(", "),
        ];
        let selectors = written
            .iter()
            .zip(WRITTEN)
            .map(|(css, at)| Selector::parse(css).map_err(|e| format!("{at}: {e}")))
            .collect::<Result<Vec<_>, _>>()?;
        for (share, at) in [
            (frame.sidebar_link_share, "frame.sidebar_link_share"),
            (frame.off_site_share, "frame.off_site_share"),
        ] {
            if !(0.0..1.0).contains(&share) {
                return Err(format!("parts.yaml: {at} is a share, 0 to below 1"));
            }
        }
        let title_separators = Regex::new(&dialogs.title_separators)
            .map_err(|e| format!("parts.yaml: dialogs.title_separators: {e}"))?;
        let FrameLines {
            line_most_links,
            link_most_characters,
            link_most_words,
            most_links,
        } = frame_lines;
        if [
            line_most_links,
            link_most_characters,
            link_most_words,
            most_links,
        ]
        .contains(&0)
        {
            return Err("parts.yaml: frame_lines: each number is at least 1".into());
        }
        check_records(&records)?;
        check_branding(&branding)?;
        Ok(Self {
            selectors,
            sidebar_link_share: frame.sidebar_link_share,
            off_site_share: frame.off_site_share,
            title_separators,
            frame_lines,
            paging: PagingWords::compile(paging)?,
            records,
            branding,
        })
    }

    /// What a reading of a page's lists into records reads by.
    pub(crate) fn records(&self) -> &RecordsSeed {
        &self.records
    }

    /// What a reading of a site's logos and look reads by.
    pub(crate) fn branding(&self) -> &BrandingSeed {
        &self.branding
    }

    /// The selectors an element is matched by ([`Viewed::matches`]), each a selector list, in the
    /// order of their places.
    pub(crate) fn selectors(&self) -> &[Selector] {
        &self.selectors
    }

    /// A reading of `page`.
    pub(crate) fn reading<'p>(self: &Arc<Self>, page: &'p ParsedPage) -> PartsReading<'p> {
        PartsReading {
            parts: self.clone(),
            page,
            held: None,
            holding: HashMap::new(),
            framing: HashMap::new(),
        }
    }
}

/// The lists' section, checked: its shares are shares, its bounds at least 1, its words and names written.
fn check_records(records: &RecordsSeed) -> Result<(), String> {
    let tables = &records.tables;
    shares(&[
        (records.least_field_share, "records.least_field_share"),
        (records.hint_text_share, "records.hint_text_share"),
        (tables.usual_width_share, "records.tables.usual_width_share"),
        (tables.alike_rows_share, "records.tables.alike_rows_share"),
        (
            tables.most_block_cells_share,
            "records.tables.most_block_cells_share",
        ),
    ])?;
    least_one(&[
        (records.most_records, "records.most_records"),
        (records.most_fields, "records.most_fields"),
        (records.most_slots, "records.most_slots"),
        (records.most_depth, "records.most_depth"),
        (
            records.card_link_most_characters,
            "records.card_link_most_characters",
        ),
        (records.most_columns, "records.most_columns"),
        (records.name_most_characters, "records.name_most_characters"),
        (
            records.part_word_least_characters,
            "records.part_word_least_characters",
        ),
        (
            records.label_most_characters,
            "records.label_most_characters",
        ),
        (tables.least_rows, "records.tables.least_rows"),
        (tables.least_columns, "records.tables.least_columns"),
        (tables.most_colspan, "records.tables.most_colspan"),
    ])?;
    let fields = records
        .field_words
        .iter()
        .flat_map(|(word, field)| [word, field]);
    written(records.value_attributes.iter(), "records.value_attributes")?;
    written(records.rating_words.iter(), "records.rating_words")?;
    written(
        records.test_id_attributes.iter(),
        "records.test_id_attributes",
    )?;
    written(fields, "records.field_words")?;
    written(records.author_labels.iter(), "records.author_labels")?;
    written(records.control_tags.iter(), "records.control_tags")?;
    written(tables.layout_tags.iter(), "records.tables.layout_tags")?;
    written(tables.cell_blocks.iter(), "records.tables.cell_blocks")
}

/// The logos' and look's section, checked: its bounds at least 1, its words and names written.
fn check_branding(branding: &BrandingSeed) -> Result<(), String> {
    least_one(&[
        (
            branding.logo_markup_most_bytes,
            "branding.logo_markup_most_bytes",
        ),
        (branding.most_listed, "branding.most_listed"),
    ])?;
    written(branding.logo_words.iter(), "branding.logo_words")?;
    written(branding.logo_marked_in.iter(), "branding.logo_marked_in")
}

/// Refused when one of `shares` is no share, 0 to 1.
fn shares(shares: &[(f64, &str)]) -> Result<(), String> {
    match shares
        .iter()
        .find(|(share, _)| !(0.0..=1.0).contains(share))
    {
        Some((_, at)) => Err(format!("parts.yaml: {at} is a share, 0 to 1")),
        None => Ok(()),
    }
}

/// Refused when one of `counts` is 0.
fn least_one(counts: &[(usize, &str)]) -> Result<(), String> {
    match counts.iter().find(|(count, _)| *count == 0) {
        Some((_, at)) => Err(format!("parts.yaml: {at} is at least 1")),
        None => Ok(()),
    }
}

/// Refused when one of `words` is blank or not written in lower case, as the page's words and
/// names are compared.
fn written<'w>(words: impl IntoIterator<Item = &'w String>, at: &str) -> Result<(), String> {
    for word in words {
        if word.trim().is_empty() {
            return Err(format!("parts.yaml: {at}: a blank word"));
        }
        if word.to_lowercase() != *word {
            return Err(format!(
                "parts.yaml: {at}: {word:?} is not written in lower case"
            ));
        }
    }
    Ok(())
}

/// What part of the page an element is, where it is no content.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Part {
    /// A notice over the page: a dialog open over it, with its lone holder.
    Notice,
    /// The page's frame: its navigation, its banner, its footer, a sidebar of links.
    Frame,
    /// What the page draws otherwise than its markup says (`drawn_otherwise`), with all it holds.
    DrawnOtherwise,
}

/// The part of the page's frame an element stands in (`parts.yaml` `frame`), by the nearest marking
/// around it that makes the frame.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FramePart {
    /// Its navigation.
    Navigation,
    /// Its banner, which shows no heading.
    Banner,
    /// Its footer.
    Footer,
    /// A sidebar of links.
    Sidebar,
}

/// The reading of one page: asked of each of its elements in turn.
pub(crate) struct PartsReading<'p> {
    parts: Arc<PageParts>,
    page: &'p ParsedPage,
    /// What the page holds, found at the first element asked.
    held: Option<Held>,
    /// Whether an element holds content.
    holding: HashMap<ElementId, bool>,
    /// What each element asked is to the frame.
    framing: HashMap<ElementId, Framing>,
}

/// What a page holds, found once.
struct Held {
    /// The lone holders of the dialogs over the page.
    notices: HashSet<ElementId>,
    /// It holds an article or the main content.
    marks_main: bool,
}

impl PartsReading<'_> {
    /// What part of the page an element is; none where it is content.
    pub(crate) fn part(&mut self, element: Viewed<'_>) -> Option<Part> {
        self.hold_page(element);
        if drawn_otherwise(element) {
            return Some(Part::DrawnOtherwise);
        }
        if self.held().notices.contains(&element.key()) {
            return Some(Part::Notice);
        }
        self.frame(element).map(|_| Part::Frame)
    }

    /// The part of the page's frame an element stands in, by the nearest marking around it (itself
    /// too) that makes the frame.
    pub(crate) fn frame(&mut self, element: Viewed<'_>) -> Option<FramePart> {
        self.hold_page(element);
        match self.framing_of(element) {
            Framing::Frame(part, _) => Some(part),
            Framing::Kept(_) => None,
        }
    }

    /// Whether the lines of short links at the page's Markdown's ends are its frame, and by what
    /// numbers.
    pub(crate) fn frame_lines(&self) -> Option<FrameLines> {
        self.held
            .as_ref()
            .filter(|held| !held.marks_main)
            .map(|_| self.parts.frame_lines)
    }

    /// What the page `element` is in holds, found at the first element asked.
    fn hold_page(&mut self, element: Viewed<'_>) {
        if self.held.is_none() {
            let held = self.found(element);
            self.held = Some(held);
        }
    }

    fn held(&self) -> &Held {
        self.held
            .as_ref()
            .expect("the page found at the first element asked")
    }

    /// Whether the page shows an element ([`ParsedPage::shows`]).
    fn shown(&self, element: Viewed<'_>) -> bool {
        self.page.shows(element.element)
    }

    /// What the page `element` is in holds: its whole tree walked once.
    fn found(&mut self, element: Viewed<'_>) -> Held {
        let mut root = element;
        while let Some(parent) = root.parent() {
            root = parent;
        }
        let mut body = None;
        let mut title = None;
        let mut marks_main = false;
        let mut dialogs = Vec::new();
        let mut left = vec![root];
        while let Some(at) = left.pop() {
            match at.tag() {
                "body" if body.is_none() => body = Some(at),
                "title" if title.is_none() => title = Some(collapsed(at.texts())),
                _ => {}
            }
            marks_main = marks_main || at.matches(ARTICLE_OR_MAIN);
            if at.matches(DIALOGS) {
                dialogs.push(at);
            }
            let first = left.len();
            left.extend(at.children());
            left[first..].reverse();
        }
        let notices = match body {
            Some(body) => self.dialogs_over_page(body, &dialogs, title.as_deref().unwrap_or("")),
            None => HashSet::new(),
        };
        Held {
            notices,
            marks_main,
        }
    }

    /// Whether an element holds content: what the parts of a page rest on.
    fn holds_content(&mut self, element: Viewed<'_>) -> bool {
        if let Some(&known) = self.holding.get(&element.key()) {
            return known;
        }
        let mut left = vec![(element, false)];
        while let Some((at, children_known)) = left.pop() {
            if self.holding.contains_key(&at.key()) {
                continue;
            }
            if children_known {
                let holds = at
                    .children()
                    .any(|child| self.holding.get(&child.key()) == Some(&true));
                self.holding.insert(at.key(), holds);
                continue;
            }
            if let Some(holds) = self.holds_by_itself(at) {
                self.holding.insert(at.key(), holds);
                continue;
            }
            left.push((at, true));
            left.extend(
                at.children()
                    .filter(|child| !self.holding.contains_key(&child.key()))
                    .map(|child| (child, false)),
            );
        }
        self.holding[&element.key()]
    }

    /// Whether an element holds content by itself, before what it holds is asked.
    fn holds_by_itself(&self, element: Viewed<'_>) -> Option<bool> {
        if !self.shown(element) {
            return Some(false);
        }
        if element.matches(DIALOG_CONTENT) {
            return Some(true);
        }
        if !element.shows_text() {
            return Some(false);
        }
        element
            .own_texts()
            .any(|text| text.chars().any(|c| !c.is_whitespace()))
            .then_some(true)
    }
}

/// Whether the page draws an element otherwise than its markup says (`drawn_otherwise`).
pub(crate) fn drawn_otherwise(element: Viewed<'_>) -> bool {
    element.matches(DRAWN_OTHERWISE)
}
