//! What an element's own cascaded values say of whether it is shown, before what is around it is
//! taken in.

use std::sync::LazyLock;

use cssparser::{Parser, Token};
use regex::Regex;

use super::Values;
use super::boxes::{Flow, flow_of, is_over_page};
use super::properties::Property;
use super::sheets::number_of;
use crate::read::elements::{Display, default_display};

/// What an element's own values say of it.
pub(super) struct Own {
    /// Taken off the page: not displayed, or transparent while set over the page and not clipped
    /// away.
    pub(super) gone: bool,
    /// Its own `display` is `none`.
    pub(super) not_displayed: bool,
    /// A clip that leaves nothing of it, or a box of at most 1 by 1 px that clips what it holds.
    pub(super) clipped: bool,
    /// Its content is skipped (`content-visibility: hidden`).
    pub(super) content_gone: bool,
    /// Its own visibility: hidden (`hidden`, `collapse`) or visible; none for one it takes from its
    /// parent.
    pub(super) hidden: Option<bool>,
}

/// The opacity at or under which an element counts as not drawn.
const TRANSPARENT_OPACITY: f64 = 0.05;

/// The values of `overflow` (and its longhands) that clip a box's content.
static CLIPPING_OVERFLOW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:hidden|clip|scroll|auto)(?-u:\b)").expect("compiles"));

/// A `clip-path` that leaves nothing of an element, whatever its size.
static EMPTY_CLIP_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:circle\(\s*0(?:px|%)?[\s)]|ellipse\(\s*0(?:px|%)?\s+0(?:px|%)?[\s)]|inset\(\s*(?:[5-9][0-9]|[0-9]{3,})%)",
    )
    .expect("compiles")
});

/// A `clip` rectangle's four edges, as written (`rect(0 0 0 0)`, `rect(1px, 1px, 1px, 1px)`).
static CLIP_RECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^rect\(\s*(-?[0-9.]+)(?:px)?[\s,]+(-?[0-9.]+)(?:px)?[\s,]+(-?[0-9.]+)(?:px)?[\s,]+(-?[0-9.]+)(?:px)?\s*\)",
    )
    .expect("compiles")
});

/// A number at the start of a value, as a script's `parseFloat` reads one.
static LEADING_NUMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[+-]?(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:[eE][+-]?[0-9]+)?").expect("compiles")
});

/// What an element of `local_name` with `values` says of itself.
pub(super) fn own(values: &Values<'_>, local_name: &str) -> Own {
    let get = |property: Property| values[property as usize];
    let display = get(Property::Display);
    let over_page = is_over_page(values);
    let flow = flow_of(values);
    // Opacity is taken only for an element set over the page.
    let transparent = over_page
        && get(Property::Opacity).is_some_and(|opacity| opacity_of(opacity) <= TRANSPARENT_OPACITY);
    let clipped = is_clipped_away(values, flow, local_name);
    let not_displayed = display == Some("none");
    Own {
        // Clipped away is read before transparent, as a browser's layout is read.
        gone: not_displayed || (transparent && !clipped),
        not_displayed,
        clipped,
        content_gone: get(Property::ContentVisibility) == Some("hidden"),
        hidden: match get(Property::Visibility) {
            Some("hidden" | "collapse") => Some(true),
            Some("visible") => Some(false),
            _ => None,
        },
    }
}

/// Whether a clip leaves nothing of the element; a `clip` holds only when it is positioned.
fn clips_all(values: &Values<'_>) -> bool {
    let get = |property: Property| values[property as usize];
    if EMPTY_CLIP_PATH.is_match(get(Property::ClipPath).unwrap_or("")) {
        return true;
    }
    let Some(rect) = CLIP_RECT.captures(get(Property::Clip).unwrap_or("")) else {
        return false;
    };
    if !matches!(get(Property::Position), Some("absolute" | "fixed")) {
        return false;
    }
    let edge = |at: usize| rect[at].parse::<f64>().unwrap_or(f64::NAN);
    let (top, right, bottom, left) = (edge(1), edge(2), edge(3), edge(4));
    bottom <= top || right <= left
}

/// Whether the element is clipped away.
fn is_clipped_away(values: &Values<'_>, flow: Option<Flow>, local_name: &str) -> bool {
    let get = |property: Property| values[property as usize];
    if clips_all(values) {
        return true;
    }
    let inline = flow == Some(Flow::Inline)
        || (flow.is_none() && default_display(local_name) == Display::Inline);
    if inline
        || !is_at_most_one_px(get(Property::Width).unwrap_or(""))
        || !is_at_most_one_px(get(Property::Height).unwrap_or(""))
    {
        return false;
    }
    let clipping = |property: Property| CLIPPING_OVERFLOW.is_match(get(property).unwrap_or(""));
    clipping(Property::Overflow)
        || clipping(Property::OverflowX)
        || clipping(Property::OverflowY)
        || get(Property::Clip).unwrap_or("auto").starts_with("rect")
        || get(Property::ClipPath).unwrap_or("none") != "none"
}

/// Whether a length is at most 1 px: one number of px up to 1, or 0 with no unit.
fn is_at_most_one_px(value: &str) -> bool {
    let mut input = Parser::new(value);
    input.skip_whitespace();
    let start = input.position();
    let Ok(token) = input.next().cloned() else {
        return false;
    };
    let number = number_of(input.slice_from(start));
    if input.next().is_ok() {
        return false;
    }
    match token {
        Token::Dimension { unit, .. } => unit.eq_ignore_ascii_case("px") && number <= 1.0,
        Token::Number { .. } => number == 0.0,
        _ => false,
    }
}

/// An opacity as a number from 0 to 1 (`0.4`, `40%`); 1 for one that is not a number (`var(--a)`).
fn opacity_of(value: &str) -> f64 {
    let Some(number) = LEADING_NUMBER
        .find(value.trim_start())
        .and_then(|found| found.as_str().parse::<f64>().ok())
    else {
        return 1.0;
    };
    if value.trim().ends_with('%') {
        number / 100.0
    } else {
        number
    }
}

#[cfg(test)]
#[path = "../../tests/unit/cascade/hiding.rs"]
mod tests;
