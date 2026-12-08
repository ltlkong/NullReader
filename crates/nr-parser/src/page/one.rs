//! The page side of one page: the one value a reading of the page asks what each element is apart
//! from its content ([`doc_markdown::LeaveOut`], [`page_reading::PageSide`]), where it stands in
//! the frame and which links page it.

use std::collections::HashSet;

use doc_markdown::{Chosen, Element, ElementId, FrameLines, LeaveOut, ParsedPage, Reason};
use page_reading::PageSide;

use super::element::Viewed;
use super::parts::{FramePart, Part, PartsReading};
use super::{BrandingSeed, LeavingOut, PageLink, Paging, RecordsSeed};

/// The page side of one page.
pub struct OnePage<'a> {
    leaving: &'a LeavingOut,
    /// The page parts' reading of the page, found once.
    reading: PartsReading<'a>,
    /// The selectors the lists name for every page and for its host.
    selectors: Chosen<'a>,
    /// The places, in the lists' set, of the rules the lists name by a class or an id asked so far.
    named: HashSet<usize>,
    /// Those of them in force from there on, chosen of the set compiled once with the lists.
    in_force: Chosen<'a>,
    /// Navigation regions that lead to the next or previous page of this content.
    pagers: HashSet<ElementId>,
}

impl std::fmt::Debug for OnePage<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnePage")
            .field("leaving", &self.leaving)
            .field("selectors", &self.selectors)
            .field("named", &self.named)
            .field("in_force", &self.in_force)
            .finish_non_exhaustive()
    }
}

impl<'a> OnePage<'a> {
    pub(super) fn new(leaving: &'a LeavingOut, page: &'a ParsedPage) -> Self {
        Self {
            reading: leaving.parts.reading(page),
            selectors: leaving.selectors(),
            leaving,
            named: HashSet::new(),
            in_force: Chosen::default(),
            pagers: HashSet::new(),
        }
    }

    /// An element as the page parts read it.
    fn viewed<'e>(&self, element: Element<'e>) -> Viewed<'e>
    where
        'a: 'e,
    {
        Viewed {
            element,
            selectors: self.leaving.parts.selectors(),
        }
    }

    /// Whether the lists name the element as a notice: by the classes and ids of the elements asked
    /// so far, or by a rule for every page and for its host.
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

    /// What the page parts say an element is; none where it is content, or in a pager.
    fn part(&mut self, element: Element<'_>) -> Option<Reason> {
        let viewed = self.viewed(element);
        if self.reading.is_directional_pager(viewed) {
            self.pagers.insert(element.id());
            return None;
        }
        if !self.pagers.is_empty() {
            let mut parent = element.parent();
            while let Some(ancestor) = parent {
                if self.pagers.contains(&ancestor.id()) {
                    return None;
                }
                parent = ancestor.parent();
            }
        }
        self.reading.part(viewed).map(|part| match part {
            Part::Notice => Reason::Notice,
            Part::Frame => Reason::Frame,
            Part::DrawnOtherwise => Reason::DrawnOtherwise,
        })
    }

    /// What it answers for each element but the frame: the notices, and what the page draws
    /// otherwise than its markup says. What reads the whole page (its look, its tables) asks it.
    pub(crate) fn notices(&mut self) -> Notices<'_, 'a> {
        Notices(self)
    }

    /// The part of the page's frame an element stands in, by the site's own marking.
    pub(crate) fn frame(&mut self, element: Element<'_>) -> Option<FramePart> {
        let viewed = self.viewed(element);
        self.reading.frame(viewed)
    }

    /// Whether an element is the site's banner, by the page parts' banner and sections, whether or
    /// not it shows a heading (the frame's banner shows none: [`FramePart::Banner`]).
    pub(crate) fn is_banner(&self, element: Element<'_>) -> bool {
        super::parts::is_banner(self.viewed(element))
    }

    /// Whether the page draws an element otherwise than its markup says: left out with all it
    /// holds.
    pub(crate) fn drawn_otherwise(&self, element: Element<'_>) -> bool {
        super::parts::drawn_otherwise(self.viewed(element))
    }

    /// The page each of the page's links (in document order) leads to beside it, in their order.
    pub(crate) fn paging(&self, links: &[PageLink<'_>]) -> Vec<Option<Paging>> {
        self.leaving.parts.paging(links)
    }

    /// What a reading of a page's lists into records reads by.
    pub(crate) fn records(&self) -> &'a RecordsSeed {
        self.leaving.parts.records()
    }

    /// What a reading of a site's logos and look reads by.
    pub(crate) fn branding(&self) -> &'a BrandingSeed {
        self.leaving.parts.branding()
    }
}

impl LeaveOut for OnePage<'_> {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        if self.named_notice(element) {
            return Some(Reason::Notice);
        }
        // The page parts read every element, so that a pager is known by what it holds.
        let part = self.part(element);
        if element.matches_any(&self.selectors) {
            return Some(Reason::Notice);
        }
        part
    }

    fn frame_lines(&mut self) -> Option<FrameLines> {
        self.reading.frame_lines().map(|lines| FrameLines {
            line_most_links: lines.line_most_links,
            link_most_characters: lines.link_most_characters,
            link_most_words: lines.link_most_words,
            most_links: lines.most_links,
        })
    }

    fn keep_trailing_links(&self) -> bool {
        !self.pagers.is_empty()
    }
}

impl PageSide for OnePage<'_> {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        LeaveOut::leave_out(self, element)
    }

    fn is_pager_label(&self, label: &str) -> bool {
        self.leaving.parts.paging_of_label(label).is_some()
    }
}

/// The page side's answer for each element, but for the page's frame ([`OnePage::notices`]).
#[derive(Debug)]
pub(crate) struct Notices<'s, 'a>(&'s mut OnePage<'a>);

impl LeaveOut for Notices<'_, '_> {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        LeaveOut::leave_out(self.0, element)
            .filter(|reason| matches!(reason, Reason::Notice | Reason::DrawnOtherwise))
    }
}
