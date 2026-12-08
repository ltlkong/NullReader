//! What the page shows of each element, by markup and its own style.

use scraper::{Html, Node};

use super::IdSet;
use super::elements::{hidden_by_markup, html_tag, never_shown};
use super::forms::{DropDown, Forms};
use super::{folded, svg};
use crate::caller::{Stop, Stopped};
use crate::cascade::Cascade;

/// The elements the page shows, outside every element it does not show.
pub(crate) fn shown(html: &Html, cascade: &Cascade, stop: &Stop<'_>) -> Result<IdSet, Stopped> {
    let folded = folded::folded_sections(html, cascade);
    let mut forms = Forms::default();
    let mut shown = IdSet::default();
    // Each element shown, with whether it stands in a folded section.
    let mut left = vec![(html.tree.root(), false)];
    while let Some((parent, in_folded)) = left.pop() {
        stop.step()?;
        for child in parent.children() {
            let Node::Element(element) = child.value() else {
                continue;
            };
            let tag = html_tag(element);
            let section = folded.contains(&child.id());
            let hidden = if section {
                false
            } else if in_folded {
                hidden_by_markup(tag, element) || cascade.not_displayed(child.id())
            } else {
                hidden_by_markup(tag, element) || cascade.hides(child.id())
            };
            if (never_shown(element) && !svg::is_root(element))
                || hidden
                || forms.drop_down(child) == DropDown::Undrawn
            {
                continue;
            }
            shown.insert(child.id());
            left.push((child, in_folded || section));
        }
    }
    Ok(shown)
}
