//! The parsers' seed kind ([`nr_shared::seed`]; sets in `worker.seeds.parser`, directories in
//! `seed/parser`): a kind of seed data ([`SeedKind`]), and the seed as written (`parts.yaml`).

use std::collections::BTreeMap;

use nr_shared::seed::{NamedSet, SeedKind};
use serde::Deserialize;

use crate::page::parts::PageParts;

/// The page parts' document.
const PARTS: &str = "parts.yaml";

/// The parsers' seed.
#[derive(Debug)]
pub struct ParserSeed;

/// The page parts as written in the one set that holds them, read and not yet checked
/// ([`ParserSeed::merge`] to [`ParserSeed::compile`]).
#[derive(Debug)]
pub struct PartsWritten(PartsSeed);

impl SeedKind for ParserSeed {
    const NAME: &'static str = "parser";
    const DOCUMENTS: &'static [&'static str] = &[PARTS];
    /// The page parts as written, in the one set that holds them.
    type Merged = PartsWritten;
    type Held = PageParts;

    /// The one set that holds `parts.yaml`: refused, saying why, when none or two do.
    fn merge(sets: &[NamedSet]) -> Result<PartsWritten, String> {
        let mut written = sets.iter().filter(|set| set.files.contains_key(PARTS));
        let Some(set) = written.next() else {
            return Err(format!("no {PARTS}"));
        };
        if let Some(other) = written.next() {
            return Err(format!(
                "{PARTS} is in two sets: {} and {}",
                set.name, other.name
            ));
        }
        set.one(PARTS)?
            .map(PartsWritten)
            .ok_or_else(|| format!("{}/{PARTS}: is empty", set.name))
    }

    /// The page parts, read and checked: refused, saying why, when they do not read or check.
    fn compile(PartsWritten(seed): PartsWritten) -> Result<PageParts, String> {
        PageParts::compile(seed)
    }
}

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
    pub records: RecordsSeed,
    pub branding: BrandingSeed,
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

/// What a reading of a page's lists into records reads by (`parts.yaml`, its section of that
/// name): its words and its bounds.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecordsSeed {
    /// The most records a list gives.
    pub most_records: usize,
    /// A field present in fewer of a list's records than this share is no field of it.
    pub least_field_share: f64,
    /// The most fields a list gives.
    pub most_fields: usize,
    /// The fewest characters a main link's text holds, on average, to be the title too.
    pub title_link_least_characters: usize,
    /// The most values read of an item.
    pub most_slots: usize,
    /// The deepest below an item's root a value is read.
    pub most_depth: usize,
    /// The fewest letters and digits text between an item's elements holds to be a value.
    pub loose_text_least_letters: usize,
    /// The most characters taken of a link that wraps a whole card.
    pub card_link_most_characters: usize,
    /// The controls, whose labels repeat in every item and are no value (tag names).
    pub control_tags: Vec<String>,
    /// An image declaring a width or height of at most this many pixels is a spacer.
    pub pixel_most_size: u64,
    /// The most columns the items' values are aligned into.
    pub most_columns: usize,
    /// The most characters of a field's name made of the page's text.
    pub name_most_characters: usize,
    /// The attributes that hold the value of an element that shows no text, in order.
    pub value_attributes: Vec<String>,
    /// The class words of a rating whose value is another of its classes.
    pub rating_words: Vec<String>,
    /// The attributes test suites address elements by, whose value names a field.
    pub test_id_attributes: Vec<String>,
    /// The class and id words that name a field, each with its field, in the order they are tried.
    pub field_words: Vec<(String, String)>,
    /// The fewest characters of a field word that also names a field as a part of a longer word.
    pub part_word_least_characters: usize,
    /// The share of an element's text a value carries for the element's marking to name it.
    pub hint_text_share: f64,
    /// The most characters of a label before a value (`Price:`).
    pub label_most_characters: usize,
    /// The words before a link that name its field the author (`by`).
    pub author_labels: Vec<String>,
    pub tables: RecordsTablesSeed,
}

/// What a reading of a page's lists asks of a data table to read it as a list of records (its
/// section's part on tables).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecordsTablesSeed {
    /// The fewest data rows of a list.
    pub least_rows: usize,
    /// The fewest columns of a list.
    pub least_columns: usize,
    /// The share of its data rows of the table's usual width.
    pub usual_width_share: f64,
    /// With no header, the share of its rows of one structure.
    pub alike_rows_share: f64,
    /// The most columns a cell is counted spanning.
    pub most_colspan: usize,
    /// What makes a cell a region laid out rather than a value, held anywhere in it (tag names).
    pub layout_tags: Vec<String>,
    /// The blocks a cell may hold up to `most_cell_blocks` of and still be a value (tag names).
    pub cell_blocks: Vec<String>,
    /// The most blocks (`cell_blocks`) a cell holds and is still a value.
    pub most_cell_blocks: usize,
    /// The largest share of cells laid out in blocks.
    pub most_block_cells_share: f64,
}

/// What a reading of a site's logos and look reads by (`parts.yaml`, its section of that name).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BrandingSeed {
    /// The words that mark a picture or its link as the logo, or name it in its file's address.
    pub logo_words: Vec<String>,
    /// The attributes a picture or its link is marked as the logo in.
    pub logo_marked_in: Vec<String>,
    /// The most bytes of an inline logo (svg markup, a `data:` image) kept as it is.
    pub logo_markup_most_bytes: usize,
    /// How many colours and fonts of the page's look are listed.
    pub most_listed: usize,
}

#[cfg(test)]
#[path = "../../tests/unit/page/seed.rs"]
mod tests;
