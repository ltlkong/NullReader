//! What the page looks like, from its style ([`StyledPage`]: `<style>` elements, `style`
//! attributes and the style sheets the page links to, which its step handed over and which give
//! the looks alone; no layout).

use std::collections::HashMap;
use std::hash::Hash;

use doc_markdown::{Colour, Element, StyledPage};
use scraper::ElementRef;

use super::shape::{FontShare, Headings, Look, PaletteColor, Style};
use page_reading::{elements, is_html_named};

/// What `styled` looks like, of its colours and fonts the first `listed` (a page's palette is a
/// handful; more is noise).
pub(super) fn of_page(styled: &StyledPage<'_>, listed: usize) -> Style {
    let root = styled.html().root_element();
    let top = root
        .children()
        .filter_map(ElementRef::wrap)
        .find(|child| is_html_named(*child, "body"))
        .unwrap_or(root);
    let mut page = look_of(styled, top);
    // The canvas shows the root's background where the body draws none.
    let background = match styled
        .look(Element::from(top))
        .and_then(doc_markdown::Look::background)
    {
        Some(colour) if colour.is_transparent() => styled
            .look(Element::from(root))
            .and_then(doc_markdown::Look::background),
        background => background,
    };
    page.background = shown_background(background);
    let heading = |level: &str| {
        let tag = format!("h{level}");
        first_shown(styled, |element| {
            is_html_named(element, &tag)
                || (element.attr("role") == Some("heading")
                    && element.attr("aria-level") == Some(level))
        })
    };
    let (palette, fonts) = drawn(styled, listed);
    Style {
        page,
        link: first_shown(styled, |element| {
            is_html_named(element, "a") && element.attr("href").is_some()
        }),
        button: first_shown(styled, |element| {
            is_html_named(element, "button")
                || element.attr("role") == Some("button")
                || (is_html_named(element, "input")
                    && element.attr("type").is_some_and(|kind| {
                        kind.eq_ignore_ascii_case("submit") || kind.eq_ignore_ascii_case("button")
                    }))
        }),
        headings: Headings {
            h1: heading("1"),
            h2: heading("2"),
            h3: heading("3"),
            h4: heading("4"),
            h5: heading("5"),
            h6: heading("6"),
        },
        palette,
        fonts,
    }
}

/// The look of the first element in page order that `matches` and the page shows.
fn first_shown(styled: &StyledPage<'_>, matches: impl Fn(ElementRef<'_>) -> bool) -> Option<Look> {
    elements(styled.html().root_element())
        .find(|element| matches(*element) && styled.shows(Element::from(*element)))
        .map(|element| look_of(styled, element))
}

/// How an element looks, its colours as hex.
fn look_of(styled: &StyledPage<'_>, element: ElementRef<'_>) -> Look {
    let look = styled.look(Element::from(element));
    Look {
        color: look
            .and_then(doc_markdown::Look::color)
            .map(|colour| colour.hex()),
        background: shown_background(look.and_then(doc_markdown::Look::background)),
        font_families: look.map_or_else(Vec::new, |look| look.font_families().to_vec()),
        font_size_px: look.and_then(doc_markdown::Look::font_size_px),
        font_weight: look.and_then(doc_markdown::Look::font_weight),
    }
}

/// A background as hex; none where it draws none (fully transparent).
fn shown_background(background: Option<Colour>) -> Option<String> {
    background
        .filter(|colour| !colour.is_transparent())
        .map(|colour| colour.hex())
}

/// The colours the page's shown text is drawn in or on (its ink, and the background it stands on)
/// and the font-family lists it is drawn in, the most characters first, each with its share of all
/// the characters drawn, the first `listed` of each.
fn drawn(styled: &StyledPage<'_>, listed: usize) -> (Vec<PaletteColor>, Vec<FontShare>) {
    let mut total = 0usize;
    let mut colours: Counted<Colour> = Counted::default();
    let mut fonts: Counted<&[String]> = Counted::default();
    for (element, text) in styled.texts() {
        let characters = text.trim().chars().count();
        let Some(look) = styled.look(element).filter(|_| characters > 0) else {
            continue;
        };
        total += characters;
        if let Some(colour) = look.color().filter(|colour| !colour.is_transparent()) {
            colours.add(colour, characters);
        }
        if let Some(ground) = ground_of(styled, element) {
            colours.add(ground, characters);
        }
        fonts.add(look.font_families(), characters);
    }
    let palette = colours
        .ranked(total, listed)
        .map(|(colour, share)| PaletteColor {
            color: colour.hex(),
            share,
        })
        .collect();
    let fonts = fonts
        .ranked(total, listed)
        .map(|(families, share)| FontShare {
            families: families.to_vec(),
            share,
        })
        .collect();
    (palette, fonts)
}

/// The background a text written in `element` stands on: the nearest one drawn, of the element or
/// of an element around it; none where none is drawn.
fn ground_of(styled: &StyledPage<'_>, element: Element<'_>) -> Option<Colour> {
    std::iter::successors(Some(element), Element::parent)
        .filter_map(|element| styled.look(element)?.background())
        .find(|colour| !colour.is_transparent())
}

/// Characters counted by what they are drawn in, in the order each was first met.
struct Counted<K> {
    counts: Vec<(K, usize)>,
    at: HashMap<K, usize>,
}

impl<K> Default for Counted<K> {
    fn default() -> Self {
        Self {
            counts: Vec::new(),
            at: HashMap::new(),
        }
    }
}

impl<K: Copy + Eq + Hash> Counted<K> {
    fn add(&mut self, key: K, characters: usize) {
        let at = *self.at.entry(key).or_insert_with(|| {
            self.counts.push((key, 0));
            self.counts.len() - 1
        });
        self.counts[at].1 += characters;
    }

    /// The first `listed`, the most characters first, each with its share of `total`, to a
    /// thousandth.
    fn ranked(mut self, total: usize, listed: usize) -> impl Iterator<Item = (K, f64)> {
        self.counts
            .sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        let total = total.max(1) as f64;
        self.counts
            .into_iter()
            .take(listed)
            .map(move |(key, count)| (key, (count as f64 / total * 1000.0).round() / 1000.0))
    }
}
