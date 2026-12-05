//! The dialogs open over the page that no notice list names (`parts.yaml` `dialogs`).

use std::collections::HashSet;

use html_markdown::ElementId;

use super::{HEADINGS, PartsReading, Viewed};
use page_reading::collapsed;

impl PartsReading<'_> {
    /// The lone holders of the dialogs over the page whose `body` is given, of those `dialogs` (in
    /// document order) that are shown, hold content and have content of the page beside their lone
    /// holder, the outermost of each, and that the page's `title` does not name.
    pub(super) fn dialogs_over_page<'a>(
        &mut self,
        body: Viewed<'a>,
        dialogs: &[Viewed<'a>],
        title: &str,
    ) -> HashSet<ElementId> {
        let mut open: Vec<Viewed<'a>> = Vec::new();
        for &dialog in dialogs {
            if open.iter().any(|outer| holds(*outer, dialog)) {
                continue;
            }
            if self.shown(dialog) && self.holds_content(dialog) {
                let holder = self.lone_holder(dialog, body);
                if self.content_beside(holder) {
                    open.push(dialog);
                }
            }
        }
        let parts: HashSet<String> = self
            .parts
            .title_separators
            .split(&title.to_lowercase())
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect();
        let mut notices = HashSet::new();
        for dialog in open {
            if !named_by(dialog, &parts) {
                let holder = self.lone_holder(dialog, body);
                notices.insert(holder.key());
            }
        }
        notices
    }

    /// What holds an element up to the body with no content of the page beside it.
    fn lone_holder<'a>(&mut self, element: Viewed<'a>, body: Viewed<'a>) -> Viewed<'a> {
        let mut top = element;
        while let Some(parent) = top.parent() {
            if parent.key() == body.key() || self.content_beside(top) {
                break;
            }
            top = parent;
        }
        top
    }

    /// Whether another element beside an element holds content.
    fn content_beside(&mut self, element: Viewed<'_>) -> bool {
        let Some(parent) = element.parent() else {
            return false;
        };
        let others: Vec<Viewed<'_>> = parent
            .children()
            .filter(|other| other.key() != element.key())
            .collect();
        others.into_iter().any(|other| self.holds_content(other))
    }
}

/// Whether `outer` is `inner` or holds it.
fn holds(outer: Viewed<'_>, inner: Viewed<'_>) -> bool {
    let mut at = Some(inner);
    while let Some(here) = at {
        if here.key() == outer.key() {
            return true;
        }
        at = here.parent();
    }
    false
}

/// Whether one of an element's headings reads, white space collapsed and case aside.
fn named_by(element: Viewed<'_>, parts: &HashSet<String>) -> bool {
    if parts.is_empty() {
        return false;
    }
    let mut left: Vec<Viewed<'_>> = element.children().collect();
    while let Some(at) = left.pop() {
        if at.matches(HEADINGS) && parts.contains(&collapsed(at.texts()).to_lowercase()) {
            return true;
        }
        left.extend(at.children());
    }
    false
}
