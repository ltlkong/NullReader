//! What the caller decides: which elements are left out, and why, and whether the conversion is to
//! stop.

mod element;
mod selector;
mod stop;

pub use element::{Element, ElementId, Text};
pub use selector::{Chosen, Selector, SelectorError, SelectorSet};
pub(crate) use stop::Stop;
pub use stop::Stopped;

/// Why an element is left out of the Markdown.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Reason {
    /// A notice over or in the page (a cookie banner, a newsletter box): on the page, but not
    /// written.
    Notice,
    /// The page's frame (its banner, navigation, footer): on the page, but not written.
    Frame,
    /// What the page draws otherwise than its markup says.
    DrawnOtherwise,
}

/// The caller's part in the reading.
pub trait LeaveOut {
    /// Why the element is left out; none to keep it.
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason>;

    /// Whether the lines of short links at the Markdown's start and end are left out as the page's
    /// frame, and by what numbers.
    fn frame_lines(&mut self) -> Option<FrameLines> {
        None
    }

    /// Keep links at the end when the caller found content pagination there.
    fn keep_trailing_links(&self) -> bool {
        false
    }
}

/// The page's frame where markup names none.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct FrameLines {
    /// The most links and images on a line of the frame.
    pub line_most_links: usize,
    /// The most characters of a link's or an image's words on a line of the frame.
    pub link_most_characters: usize,
    /// The most words of a link's or an image's words on a line of the frame.
    pub link_most_words: usize,
    /// The most links and images the frame's lines at one end hold together.
    pub most_links: usize,
}

/// The caller that decides nothing: every element the markup shows is kept.
#[derive(Clone, Copy, Default, Debug)]
pub struct KeepAll;

impl LeaveOut for KeepAll {
    fn leave_out(&mut self, _element: Element<'_>) -> Option<Reason> {
        None
    }
}

#[cfg(test)]
#[path = "../../tests/unit/caller/mod.rs"]
mod tests;
