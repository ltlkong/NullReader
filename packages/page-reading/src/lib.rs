//! Reads a parsed page as a reader sees it: elements, hidden content,
//! repeated items and the main list, tables on their grid, and the page's
//! kind as tag paths.
//!
//! It works only on what the page shows; anything else to leave out is asked of the caller through
//! [`PageSide`].

mod dom;
mod lists;
mod tables;
mod text;

pub use dom::Dom;
pub use dom::elements::{elements, is_html, is_html_named, rel_of, shown_elements};
pub use dom::hash::{SEED, mix};
pub use dom::kind::tag_paths;
pub use dom::labels::class_stem;
pub use dom::paths::PathSets;
pub use dom::shown::{shown_children, shows};
pub use lists::join::join;
pub use lists::main::choose::{Candidate, Source, choose};
pub use lists::main::filter::{Context, is_empty, is_pagination, is_running_text};
pub use lists::main::{PageSide, item_lists};
pub use lists::{Item, find_runs};
pub use tables::grid::{Grid, Slot};
pub use tables::rule::{has_header, lays_out};
pub use tables::{Cell, Heads, Kind, Row, TableModel, role_of};
pub use text::names::segments;
pub use text::visible::{INLINE_TAGS, bounded_text, direct_text, visible_text};
pub use text::{MAX_TEXT_CHARS, TextBuf, collapsed, collapsed_len};

/// Pages for the package's tests, parsed as a caller reads them.
#[cfg(test)]
#[path = "../tests/support/sample.rs"]
mod sample;
