//! What the parsers tell the shared reading of a page's lists ([`page_reading::PageSide`]) of one
//! page.

use html_markdown::{Chosen, Element, LeaveOut, ParsedPage, Reason};
use page_reading::PageSide;

use super::{LeavingOut, PageCaller};

/// The page side of one page's lists.
#[derive(Debug)]
pub struct ListSide<'a> {
    leaving: &'a LeavingOut,
    caller: PageCaller<'a>,
    selectors: Chosen<'a>,
}

impl<'a> ListSide<'a> {
    pub(super) fn new(leaving: &'a LeavingOut, page: &'a ParsedPage) -> Self {
        Self {
            leaving,
            caller: leaving.caller(page),
            selectors: leaving.selectors(),
        }
    }
}

impl PageSide for ListSide<'_> {
    fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
        self.caller.leave_out(element).or_else(|| {
            element
                .matches_any(&self.selectors)
                .then_some(Reason::Notice)
        })
    }

    fn is_pager_label(&self, label: &str) -> bool {
        self.leaving.paging_of_label(label).is_some()
    }
}
