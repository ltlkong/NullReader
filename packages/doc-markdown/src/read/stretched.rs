//! Links stretched over a card to make it all clickable.

use ego_tree::NodeRef;
use scraper::Node;

use super::elements::html_tag;
use super::names::own_name;
use super::rows::holds_content;
use super::{IdMap, IdSet, Reading};
use crate::address::{link_address, written_form};

/// The share of a stretched link's name that the shown words it is put on must make up.
const HALF_OF_NAME: f64 = 0.5;

/// Where a page's stretched links are written.
#[derive(Default)]
pub(crate) struct Stretched {
    /// For each element whose shown words a stretched link's name repeats, that link's address.
    link_on: IdMap<String>,
    /// For each stretched link written apart, the name it is written with.
    with_name: IdMap<String>,
}

/// A link stretched over a card: the card it lies over, its name and its address.
struct Found<'a> {
    link: NodeRef<'a, Node>,
    card: NodeRef<'a, Node>,
    name: String,
    address: String,
}

impl<'a> Reading<'a> {
    /// The address of the link stretched over its card that is written on an element's words.
    pub(crate) fn stretched_link_on(&self, element: NodeRef<'_, Node>) -> Option<&str> {
        self.stretched
            .link_on
            .get(&element.id())
            .map(String::as_str)
    }

    /// The name a link stretched over its card is written with, where no words of its card take it.
    pub(crate) fn stretched_name(&self, link: NodeRef<'_, Node>) -> Option<&str> {
        self.stretched.with_name.get(&link.id()).map(String::as_str)
    }

    /// Where the page's stretched links are written (see the module's comment), read once for the
    /// whole page.
    pub(super) fn stretched_links(&mut self) -> Stretched {
        let mut stretched = Stretched::default();
        let found: Vec<Found<'a>> = self
            .html
            .tree
            .root()
            .descendants()
            .filter_map(|node| self.stretched_link_of(node))
            .collect();
        let Some(longest) = found.iter().map(|found| found.name.chars().count()).max() else {
            return stretched;
        };
        for found in found {
            let Some(title) = self.repeated_words_of(&found, longest) else {
                stretched.with_name.insert(found.link.id(), found.name);
                continue;
            };
            // The links the title's words already lead by.
            let mut others = self.links_around(title, found.link, found.card);
            if let Some(first) = stretched.link_on.get(&title.id()) {
                others.push(Some(first.clone()));
            }
            if others
                .iter()
                .any(|other| other.as_deref() != Some(found.address.as_str()))
            {
                stretched.with_name.insert(found.link.id(), found.name);
            } else if others.is_empty() {
                stretched.link_on.insert(title.id(), found.address);
            }
        }
        stretched
    }

    /// The link an element is, stretched over its card; none for any other element.
    fn stretched_link_of(&self, element: NodeRef<'a, Node>) -> Option<Found<'a>> {
        let own = element.value().as_element()?;
        if html_tag(own) != "a"
            || !self.cascade.layout(element.id()).covers
            || !self.shown(element)
            || holds_content(self.cascade, element)
        {
            return None;
        }
        let address = written_form(own.attr("href")?, self.base.as_ref(), link_address)?;
        let name = own_name(own, &self.clipped_name_of(element))?;
        if !self.covers_content(element) {
            return None;
        }
        let card = element
            .ancestors()
            .filter(|up| up.value().is_element())
            .find(|up| holds_content(self.cascade, *up))?;
        Some(Found {
            link: element,
            card,
            name,
            address,
        })
    }

    /// The element of a stretched link's card showing the words its name repeats (see the module's
    /// comment).
    fn repeated_words_of(
        &mut self,
        found: &Found<'a>,
        longest: usize,
    ) -> Option<NodeRef<'a, Node>> {
        let own: IdSet = found.link.descendants().map(|node| node.id()).collect();
        let least = found.name.chars().count() as f64 * HALF_OF_NAME;
        let mut best: Option<(NodeRef<'a, Node>, usize)> = None;
        for element in found.card.descendants() {
            let Some(inner) = element.value().as_element() else {
                continue;
            };
            if own.contains(&element.id()) || is_unlinkable(html_tag(inner)) || !self.shown(element)
            {
                continue;
            }
            let Some(shown) = self.line_words(element, longest) else {
                continue;
            };
            let length = shown.chars().count();
            if shown.is_empty() || (length as f64) < least || !found.name.contains(&shown) {
                continue;
            }
            let holds_unlinkable = element.descendants().any(|inner| {
                inner
                    .value()
                    .as_element()
                    .is_some_and(|inner| is_unlinkable(html_tag(inner)))
            });
            if holds_unlinkable {
                continue;
            }
            // Of the same words, the innermost: visited in order, one inside the best comes after
            // it.
            let wins = best.is_none_or(|(at, most)| {
                length > most || (length == most && element.ancestors().any(|up| up == at))
            });
            if wins {
                best = Some((element, length));
            }
        }
        best.map(|(element, _)| element)
    }

    /// The addresses of the links in or around an element up to its card, the stretched link aside.
    fn links_around(
        &self,
        element: NodeRef<'a, Node>,
        stretched: NodeRef<'a, Node>,
        card: NodeRef<'a, Node>,
    ) -> Vec<Option<String>> {
        let around = std::iter::successors(Some(element), ego_tree::NodeRef::parent)
            .take_while(|up| *up != card);
        around
            .chain(element.descendants().skip(1))
            .filter(|one| *one != stretched)
            .filter_map(|one| {
                let own = one.value().as_element()?;
                let href = (html_tag(own) == "a").then(|| own.attr("href")).flatten()?;
                Some(written_form(href, self.base.as_ref(), link_address))
            })
            .collect()
    }
}

/// Whether Markdown writes an element of `tag` by a structure of its own.
fn is_unlinkable(tag: &str) -> bool {
    matches!(
        tag,
        "ul" | "ol"
            | "menu"
            | "dl"
            | "table"
            | "thead"
            | "tbody"
            | "tfoot"
            | "tr"
            | "td"
            | "th"
            | "pre"
    )
}
