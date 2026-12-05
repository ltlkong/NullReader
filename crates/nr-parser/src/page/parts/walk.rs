//! What the parts of a page rest on: whether an element holds content.

use super::{DIALOG_CONTENT, PartsReading, Viewed};

impl PartsReading<'_> {
    /// Whether an element holds content.
    pub(super) fn holds_content(&mut self, element: Viewed<'_>) -> bool {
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
