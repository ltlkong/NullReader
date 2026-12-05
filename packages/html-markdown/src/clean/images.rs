//! Images by address and alt text, minus decoration (HTML only).

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;

use super::Builder;
use super::Role;
use super::tree::Kind;
use crate::address::image_address;
use crate::read::Reading;
use crate::read::elements::html_tag;
use crate::read::style::{Declared, Side, attribute_side};
use crate::text::{collapsed, holds_words};

/// The most CSS px an image's style or `width` and `height` attributes set it to, on each side, for
/// an image with no alternative text to be decoration.
const SMALL_IMAGE_MOST_PX: f32 = 64.0;

/// How many elements up from an image its card may stand: the image's link, its frame, the card.
const CARD_MOST_LEVELS: usize = 4;

/// The fewest characters of alternative text taken for a card's title: a name, not `Logo`.
const CARD_TITLE_LEAST_CHARACTERS: usize = 20;

/// The most characters of an element's words read as a card's title: a product's long name.
const CARD_TITLE_MOST_CHARACTERS: usize = 300;

impl<'a> Builder<'_, 'a> {
    /// An image, written unless it is decoration.
    pub(super) fn image(&mut self, node: NodeRef<'a, Node>, element: &Element) {
        let address = image_address(element, &self.reading.base).map(String::from);
        let alt = element.attr("alt").unwrap_or("");
        if !holds_words(alt) && is_small_by_set_size(element) {
            // A link that shows nothing else is written with it.
            if let Some(Role::Link { small_image }) = self.innermost_link() {
                small_image.get_or_insert_with(|| address.clone());
            }
        }
        if !is_written(self.reading, element, address.as_deref()) {
            return;
        }
        if let Some(src) = address {
            let mut alt = collapsed(alt);
            if self.repeats_card_title(node, &alt) {
                alt.clear();
            }
            self.tree.append(self.current, Kind::Image { src, alt });
        }
    }

    /// Whether an image's alternative text is the words an element of its card shows.
    fn repeats_card_title(&mut self, image: NodeRef<'a, Node>, alt: &str) -> bool {
        let length = alt.chars().count();
        if !(CARD_TITLE_LEAST_CHARACTERS..=CARD_TITLE_MOST_CHARACTERS).contains(&length) {
            return false;
        }
        let alt = alt.to_lowercase();
        let reading = &mut *self.reading;
        if names_its_link(reading, image) {
            return false;
        }
        let mut card = image.parent().filter(|parent| parent.value().is_element());
        for _ in 0..CARD_MOST_LEVELS {
            let Some(at) = card else {
                break;
            };
            let titled = at.descendants().any(|title| {
                title != image
                    && title.value().is_element()
                    && reading.shown(title)
                    && reading
                        .line_words(title, CARD_TITLE_MOST_CHARACTERS)
                        .is_some_and(|words| words.to_lowercase() == alt)
            });
            if titled {
                return true;
            }
            card = at.parent().filter(|parent| parent.value().is_element());
        }
        false
    }
}

/// Whether an image stands in a link that shows no words: its alternative text is the link's text.
fn names_its_link<'a>(reading: &mut Reading<'a>, image: NodeRef<'a, Node>) -> bool {
    let Some(link) = image.ancestors().find(|at| {
        at.value()
            .as_element()
            .is_some_and(|element| html_tag(element) == "a")
    }) else {
        return false;
    };
    reading
        .line_words(link, CARD_TITLE_MOST_CHARACTERS)
        .is_some_and(|words| words.is_empty())
}

/// Whether an image at `address` is written: it has an address, and it is no decoration.
pub(super) fn is_written(reading: &Reading<'_>, image: &Element, address: Option<&str>) -> bool {
    address.is_some_and(|address| {
        holds_words(image.attr("alt").unwrap_or(""))
            || !(is_small_by_set_size(image) || reading.is_repeated(address))
    })
}

/// Whether an image's size as the page sets it makes it small.
fn is_small_by_set_size(image: &Element) -> bool {
    let declared = image.attr("style").map(Declared::of);
    let side = |declared: Option<Side>, attribute: &str| match declared {
        Some(Side::Unset) | None => image.attr(attribute).map_or(Side::Unset, attribute_side),
        Some(side) => side,
    };
    let sides = [
        side(declared.map(|declared| declared.width), "width"),
        side(declared.map(|declared| declared.height), "height"),
    ];
    let set: Vec<Side> = sides
        .into_iter()
        .filter(|side| *side != Side::Unset)
        .collect();
    !set.is_empty()
        && set
            .iter()
            .all(|side| matches!(side, Side::Px(px) if *px <= SMALL_IMAGE_MOST_PX))
}

#[cfg(test)]
#[path = "../../tests/unit/clean/images.rs"]
mod tests;
