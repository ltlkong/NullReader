//! The answer for each element of one page ([`html_markdown::LeaveOut`]).

use std::collections::HashSet;

use html_markdown::{Chosen, Element, FrameLines, LeaveOut, ParsedPage, Reason};

use super::LeavingOut;
use super::element::Viewed;
use super::parts::{Part, PartsReading};

/// What answers for the elements of one page.
pub struct PageCaller<'a> {
    leaving: &'a LeavingOut,
    reading: PartsReading<'a>,
    /// The places, in the lists' set, of the rules the lists name by a class or an id asked so far.
    named: HashSet<usize>,
    /// Those of them in force from there on, chosen of the set compiled once with the lists.
    in_force: Chosen<'a>,
}

impl std::fmt::Debug for PageCaller<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PageCaller")
            .field("leaving", &self.leaving)
            .field("named", &self.named)
            .field("in_force", &self.in_force)
            .finish_non_exhaustive()
    }
}

impl<'a> PageCaller<'a> {
    pub(super) fn new(leaving: &'a LeavingOut, page: &'a ParsedPage) -> Self {
        Self {
            reading: leaving.parts.reading(page),
            leaving,
            named: HashSet::new(),
            in_force: Chosen::default(),
        }
    }

    /// Whether the lists name the element as a notice by the classes and ids of the elements asked
    /// so far.
    fn named_notice(&mut self, element: Element<'_>) -> bool {
        let id = element.attr("id").filter(|id| !id.is_empty());
        let classes = element.attr("class").unwrap_or("");
        if id.is_some() || !classes.trim().is_empty() {
            let named: Vec<usize> = self
                .leaving
                .notices
                .named_by(classes.split_ascii_whitespace(), id)
                .into_iter()
                .filter(|&place| self.named.insert(place))
                .collect();
            self.leaving.notices.choose_into(&mut self.in_force, &named);
        }
        element.matches_any(&self.in_force)
    }
}

impl LeaveOut for PageCaller<'_> {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        if self.named_notice(element) {
            return Some(Reason::Notice);
        }
        let viewed = Viewed {
            element,
            selectors: self.leaving.parts.selectors(),
        };
        self.reading.part(viewed).map(|part| match part {
            Part::Notice => Reason::Notice,
            Part::Frame => Reason::Frame,
            Part::DrawnOtherwise => Reason::DrawnOtherwise,
        })
    }

    fn frame_lines(&mut self) -> Option<FrameLines> {
        self.reading.frame_lines().map(|lines| FrameLines {
            line_most_links: lines.line_most_links,
            link_most_characters: lines.link_most_characters,
            link_most_words: lines.link_most_words,
            most_links: lines.most_links,
        })
    }
}
