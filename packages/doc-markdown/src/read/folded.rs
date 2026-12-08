//! Folded sections: content a reader opens with a click counts as page content though not drawn
//! yet.

use std::collections::HashMap;

use ego_tree::NodeRef;
use scraper::{Html, Node};

use super::IdSet;
use super::elements::{hidden_by_markup, html_tag, never_shown};
use crate::cascade::Cascade;
use crate::text::{holds_words, is_blank};

/// Tags of elements that are no section of the page's content: a form's input, a dialog, a
/// navigation.
const NO_SECTION_TAGS: [&str; 3] = ["input", "dialog", "nav"];

/// Roles of what a control opens over the page or beside it, no section of its content.
const CONTROL_OPENED_ROLES: [&str; 5] = ["dialog", "alertdialog", "navigation", "menu", "listbox"];

/// The attributes script frameworks hide their elements by until they run, each page's own sheet
/// setting them `display: none`.
const CLOAK_ATTRIBUTES: [&str; 3] = ["v-cloak", "x-cloak", "ng-cloak"];

/// What a framework writes its values into when it runs (`{{ answer }}`): no content of the page
/// yet.
const TEMPLATE_TEXT: &str = "{{";

/// The characters of text an element folded under what a control opens holds beyond which it is a
/// section.
const SECTION_LEAST_CHARACTERS: usize = 50;

/// How many elements around a control are looked past for the content after it.
const MOST_WRAPPERS: usize = 2;

/// The outermost elements of the page's folded sections, what the page shows read from its markup
/// and its own style (`cascade`).
pub(crate) fn folded_sections(html: &Html, cascade: &Cascade) -> IdSet {
    let page = Page::read(html, cascade);
    let mut sections = Vec::new();
    for &element in &page.elements {
        let Node::Element(value) = element.value() else {
            continue;
        };
        let shown = !page.is_hidden(element);
        if html_tag(value) == "details" && value.attr("open").is_none() && shown {
            page.folded_in_details(element, &mut sections);
        } else if value.attr("aria-expanded") == Some("false") && shown {
            page.folded_by(element, &mut sections);
        } else if value.attr("role") == Some("tabpanel") {
            page.folded_by_tab(element, &mut sections);
        } else if is_stateless_button(element) && shown {
            page.folded_by_cloak(element, &mut sections);
        }
    }
    sections.into_iter().map(|section| section.id()).collect()
}

/// The page as the folded sections are read.
struct Page<'a> {
    /// The elements that may show text of the page, in order.
    elements: Vec<NodeRef<'a, Node>>,
    /// Those the page does not show as it stands.
    hidden: IdSet,
    /// Those that hide themselves, by their markup or their own `display: none`.
    hiding: IdSet,
    /// The first element of each id.
    by_id: HashMap<&'a str, NodeRef<'a, Node>>,
    /// The elements whose `aria-controls` names each id.
    controls_of: HashMap<&'a str, Vec<NodeRef<'a, Node>>>,
}

impl<'a> Page<'a> {
    /// The page read in one walk of its elements, none under one that never shows text of the page.
    fn read(html: &'a Html, cascade: &Cascade) -> Self {
        let mut page = Self {
            elements: Vec::new(),
            hidden: IdSet::default(),
            hiding: IdSet::default(),
            by_id: HashMap::new(),
            controls_of: HashMap::new(),
        };
        let mut left: Vec<(NodeRef<'a, Node>, bool)> = html
            .tree
            .root()
            .children()
            .rev()
            .map(|child| (child, false))
            .collect();
        while let Some((node, hidden_around)) = left.pop() {
            let Node::Element(element) = node.value() else {
                continue;
            };
            let by_markup = hidden_by_markup(html_tag(element), element);
            let hides_itself = by_markup || cascade.not_displayed(node.id());
            let unshown = never_shown(element);
            let hidden = hidden_around || by_markup || unshown || cascade.hides(node.id());
            if hides_itself {
                page.hiding.insert(node.id());
            }
            if hidden {
                page.hidden.insert(node.id());
            }
            if unshown {
                continue;
            }
            page.elements.push(node);
            if let Some(id) = element.attr("id") {
                page.by_id.entry(id).or_insert(node);
            }
            for id in element
                .attr("aria-controls")
                .into_iter()
                .flat_map(str::split_ascii_whitespace)
            {
                page.controls_of.entry(id).or_default().push(node);
            }
            left.extend(node.children().rev().map(|child| (child, hidden)));
        }
        page
    }

    fn is_hidden(&self, element: NodeRef<'_, Node>) -> bool {
        self.hidden.contains(&element.id())
    }

    /// Whether an element may be a folded section, as the page stands: not shown, and a section.
    fn may_be_folded(&self, element: NodeRef<'_, Node>) -> bool {
        self.is_hidden(element) && may_be_section(element)
    }

    /// The elements an attribute of `element` names by their ids, the first of each id.
    fn named_by(&self, element: NodeRef<'a, Node>, attribute: &str) -> Vec<NodeRef<'a, Node>> {
        element
            .value()
            .as_element()
            .and_then(|element| element.attr(attribute))
            .into_iter()
            .flat_map(str::split_ascii_whitespace)
            .filter_map(|id| self.by_id.get(id).copied())
            .collect()
    }

    /// Whether the elements under `opened` hold content, and the page shows none of it.
    fn shows_none_of_its_content(&self, opened: NodeRef<'a, Node>) -> bool {
        let mut holds = false;
        let mut left: Vec<NodeRef<'a, Node>> = child_elements(opened).collect();
        while let Some(next) = left.pop() {
            if is_content(next) {
                if !self.is_hidden(next) {
                    return false;
                }
                holds = true;
            }
            left.extend(child_elements(next));
        }
        holds
    }

    /// The sections folded by their own markup under `opened`, what a control opens.
    fn folded_under(&self, opened: NodeRef<'a, Node>, sections: &mut Vec<NodeRef<'a, Node>>) {
        if self.is_hidden(opened) || !self.shows_none_of_its_content(opened) {
            return;
        }
        let mut left: Vec<NodeRef<'a, Node>> = child_elements(opened).rev().collect();
        while let Some(next) = left.pop() {
            if !self.hiding.contains(&next.id()) {
                left.extend(child_elements(next).rev());
                continue;
            }
            if holds_more_text_than(next, SECTION_LEAST_CHARACTERS) && may_be_section(next) {
                sections.push(next);
            }
        }
    }

    /// The folded sections in what a control opens.
    fn folded_in(&self, opened: NodeRef<'a, Node>, sections: &mut Vec<NodeRef<'a, Node>>) {
        if !may_be_section(opened) {
            return;
        }
        if self.may_be_folded(opened) {
            sections.push(opened);
        } else {
            self.folded_under(opened, sections);
        }
    }

    /// The folded sections a control with `aria-expanded="false"` opens.
    fn folded_by(&self, control: NodeRef<'a, Node>, sections: &mut Vec<NodeRef<'a, Node>>) {
        if opens_popup(control) {
            return;
        }
        let named = self.named_by(control, "aria-controls");
        if !named.is_empty() {
            for opened in named {
                self.folded_in(opened, sections);
            }
            return;
        }
        let mut from = Some(control);
        for _ in 0..=MOST_WRAPPERS {
            let Some(at) = from else {
                return;
            };
            let next = next_element(at);
            if let Some(next) = next.filter(|&next| self.is_hidden(next)) {
                self.folded_in(next, sections);
                return;
            }
            if let Some(next) = next.filter(|&next| may_be_section(next)) {
                let before = sections.len();
                self.folded_under(next, sections);
                if sections.len() > before {
                    return;
                }
            }
            from = at.parent().filter(|parent| parent.value().is_element());
        }
    }

    /// The folded section a button that declares no state opens.
    fn folded_by_cloak(&self, button: NodeRef<'a, Node>, sections: &mut Vec<NodeRef<'a, Node>>) {
        let Some(next) = next_element(button) else {
            return;
        };
        let Some(element) = next.value().as_element() else {
            return;
        };
        if CLOAK_ATTRIBUTES
            .iter()
            .any(|&name| element.attr(name).is_some())
            && self.may_be_folded(next)
            && !text_of(next).contains(TEMPLATE_TEXT)
        {
            sections.push(next);
        }
    }

    /// The folded sections of a `details` that is not open.
    fn folded_in_details(&self, details: NodeRef<'a, Node>, sections: &mut Vec<NodeRef<'a, Node>>) {
        let is_summary = |child: &NodeRef<'_, Node>| {
            child
                .value()
                .as_element()
                .is_some_and(|element| html_tag(element) == "summary")
        };
        if child_elements(details)
            .find(is_summary)
            .is_some_and(opens_popup)
        {
            return;
        }
        sections.extend(
            child_elements(details)
                .filter(|child| !is_summary(child) && self.may_be_folded(*child)),
        );
    }

    /// The folded sections a shown tab opens with its tab panel `panel`, one the page does not
    /// show.
    fn folded_by_tab(&self, panel: NodeRef<'a, Node>, sections: &mut Vec<NodeRef<'a, Node>>) {
        if !self.may_be_folded(panel) {
            return;
        }
        let controlling = panel
            .value()
            .as_element()
            .and_then(|element| element.attr("id"))
            .and_then(|id| self.controls_of.get(id))
            .into_iter()
            .flatten()
            .copied()
            .filter(|&control| {
                let role = control.value().as_element().and_then(|e| e.attr("role"));
                role == Some("tab") && !opens_popup(control)
            });
        let mut tabs = self
            .named_by(panel, "aria-labelledby")
            .into_iter()
            .chain(controlling);
        if !tabs.any(|tab| !self.is_hidden(tab)) {
            return;
        }
        let mut opened = vec![panel];
        let mut up = panel.parent().filter(|parent| parent.value().is_element());
        while let Some(around) = up.filter(|&around| self.is_hidden(around)) {
            if !may_be_section(around) {
                return;
            }
            opened.push(around);
            up = around.parent().filter(|parent| parent.value().is_element());
        }
        sections.extend(opened);
    }
}

/// An element's child elements, but those that never show text of the page.
fn child_elements(
    element: NodeRef<'_, Node>,
) -> impl DoubleEndedIterator<Item = NodeRef<'_, Node>> {
    element
        .children()
        .filter(|child| child.value().as_element().is_some_and(|e| !never_shown(e)))
}

/// The element after `element` among its siblings, those that never show text of the page passed
/// over.
fn next_element(element: NodeRef<'_, Node>) -> Option<NodeRef<'_, Node>> {
    element.next_siblings().find(|sibling| {
        sibling
            .value()
            .as_element()
            .is_some_and(|e| !never_shown(e))
    })
}

/// Whether an element may be a section of the page's content.
fn may_be_section(element: NodeRef<'_, Node>) -> bool {
    element.value().as_element().is_some_and(|element| {
        !NO_SECTION_TAGS.contains(&html_tag(element))
            && element.attr("popover").is_none()
            && !element
                .attr("role")
                .is_some_and(|role| CONTROL_OPENED_ROLES.contains(&role))
    })
}

/// Whether a control opens a menu or a dialog over the page (`aria-haspopup` other than `false`).
fn opens_popup(control: NodeRef<'_, Node>) -> bool {
    control
        .value()
        .as_element()
        .and_then(|element| element.attr("aria-haspopup"))
        .is_some_and(|popup| popup != "false")
}

/// Whether an element is a `<button>` that declares no state it opens.
fn is_stateless_button(element: NodeRef<'_, Node>) -> bool {
    element.value().as_element().is_some_and(|element| {
        html_tag(element) == "button"
            && element.attr("aria-expanded").is_none()
            && element.attr("aria-haspopup").is_none()
    })
}

/// Whether an element shows content of its own: words, or an image.
fn is_content(element: NodeRef<'_, Node>) -> bool {
    element
        .value()
        .as_element()
        .is_some_and(|value| html_tag(value) == "img")
        || element.children().any(|child| match child.value() {
            Node::Text(text) => holds_words(text),
            _ => false,
        })
}

/// The text an element holds, but that of what never shows text of the page.
fn text_of(element: NodeRef<'_, Node>) -> String {
    let mut text = String::new();
    let mut left = vec![element];
    while let Some(node) = left.pop() {
        match node.value() {
            Node::Text(words) => text.push_str(words),
            Node::Element(value) if node == element || !never_shown(value) => {
                left.extend(node.children().rev());
            }
            _ => {}
        }
    }
    text
}

/// Whether an element holds more than `most` characters of text, white space collapsed.
fn holds_more_text_than(element: NodeRef<'_, Node>, most: usize) -> bool {
    let mut characters = 0;
    let mut space = false;
    let mut left = vec![element];
    while let Some(node) = left.pop() {
        match node.value() {
            Node::Text(words) => {
                for c in words.chars() {
                    if is_blank(c) {
                        space = characters > 0;
                        continue;
                    }
                    characters += 1 + usize::from(std::mem::take(&mut space));
                    if characters > most {
                        return true;
                    }
                }
            }
            Node::Element(value) if node == element || !never_shown(value) => {
                left.extend(node.children().rev());
            }
            _ => {}
        }
    }
    false
}

#[cfg(test)]
#[path = "../../tests/unit/read/folded.rs"]
mod tests;
