//! Repetition that is not data.

use doc_markdown::{Element, Reason};

use super::PageSide;
use crate::dom::Dom;
use crate::lists::Item;
use crate::text::visible::{INLINE_TAGS, visible_text};

/// Share of items that must look like page numbers / next-prev links for a list to be a pager.
const PAGER_ITEM_SHARE: f64 = 0.6;

/// Text-level elements: a run made only of these is running text.
const PROSE_TAGS: &[&str] = &[
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "pre",
    "br",
    "hr",
];

/// Plain list entries: bullets without links or images are text, not records.
const BULLET_TAGS: &[&str] = &["li", "dt", "dd"];

/// Whether each node of a page is left out of its lists.
#[derive(Debug)]
pub struct Context {
    excluded: Vec<bool>,
}

impl Context {
    /// What `side` leaves out of every node of `dom`.
    pub fn new(dom: &Dom<'_>, side: &mut dyn PageSide) -> Self {
        let mut excluded = vec![false; dom.len()];
        // Whether the element is asked into.
        let mut ask = |ix: usize| {
            let reason = side.leave_out(Element::from(dom.node(ix).el));
            excluded[ix] = matches!(
                reason,
                Some(Reason::Frame | Reason::Notice | Reason::DrawnOtherwise)
            );
            reason.is_none()
        };
        let mut left = Vec::new();
        if !dom.is_empty() && ask(0) {
            left.push(0);
        }
        while let Some(parent) = left.pop() {
            let asked_into: Vec<usize> = dom
                .node(parent)
                .children
                .iter()
                .copied()
                .filter(|&child| ask(child))
                .collect();
            left.extend(asked_into.into_iter().rev());
        }
        for ix in 0..dom.len() {
            if let Some(parent) = dom.node(ix).parent {
                excluded[ix] |= excluded[parent];
            }
        }
        Context { excluded }
    }

    /// Whether `ix` is (inside) the page's frame, a notice or what the page draws otherwise than
    /// its markup says.
    pub fn excluded(&self, ix: usize) -> bool {
        self.excluded[ix]
    }
}

/// Sequences of paragraphs, headings and inline elements (an article body), or bullet points that
/// are plain text.
pub(crate) fn is_running_text(dom: &Dom<'_>, items: &[Item]) -> bool {
    // Link roots are excluded: siblings that are each one `<a>` are a link list, not prose.
    let roots_are = |tags: &[&str]| {
        items.iter().flatten().all(|&ix| {
            let tag = dom.node(ix).tag;
            tag != "a" && (tags.contains(&tag) || INLINE_TAGS.contains(&tag))
        })
    };
    let only_text_below = |allow_links: bool| {
        items.iter().flatten().all(|&ix| {
            (ix + 1..dom.node(ix).end).all(|d| {
                let tag = dom.node(d).tag;
                tag == "br" || (INLINE_TAGS.contains(&tag) && (allow_links || tag != "a"))
            })
        })
    };
    (roots_are(PROSE_TAGS) && only_text_below(true))
        || (roots_are(BULLET_TAGS) && only_text_below(false))
}

/// Page numbers and next/previous links.
pub(crate) fn is_pagination(dom: &Dom<'_>, items: &[Item], side: &dyn PageSide) -> bool {
    let pager_like = items
        .iter()
        .filter(|item| {
            let text: String = item
                .iter()
                .map(|&ix| visible_text(dom.page(), dom.node(ix).el))
                .collect::<Vec<_>>()
                .join(" ");
            let text = text
                .trim_matches(|c: char| !c.is_alphanumeric())
                .to_lowercase();
            text.is_empty()
                || text.chars().all(|c| c.is_ascii_digit())
                || side.is_pager_label(&text)
        })
        .count();
    pager_like as f64 >= PAGER_ITEM_SHARE * items.len() as f64
}

/// Items without any text or image: spacers, icons, decoration.
pub(crate) fn is_empty(dom: &Dom<'_>, items: &[Item]) -> bool {
    items.iter().flatten().all(|&ix| {
        dom.node(ix).text_len == 0 && !(ix..dom.node(ix).end).any(|d| dom.node(d).tag == "img")
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/lists/main/filter.rs"]
mod tests;
