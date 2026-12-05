//! How an element's style draws its words, what tells a price's cents from its amount
//! (read/prices.rs).

use cssparser::{Parser, Token};

use super::Values;
use super::properties::Property;
use super::sheets::number_of;

/// The font size of `medium`, CSS px: the page's own, and its root's where its style sets none.
pub(super) const MEDIUM_FONT_PX: f32 = 16.0;

/// The absolute font size keywords, CSS px, as Chromium sets them for a `medium` of 16 px (CSS
/// Fonts 4, 2.5).
const FONT_SIZE_KEYWORDS: [(&str, f32); 7] = [
    ("xx-small", 9.0),
    ("x-small", 10.0),
    ("small", 13.0),
    ("medium", 16.0),
    ("large", 18.0),
    ("x-large", 24.0),
    ("xx-large", 32.0),
];

/// How much `smaller` and `larger` scale the parent's font (Chromium's ratio between keyword
/// sizes).
const RELATIVE_FONT_RATIO: f32 = 1.2;

/// The `vertical-align` keywords that raise an element above its line.
const RAISING_ALIGN_KEYWORDS: [&str; 3] = ["super", "top", "text-top"];

/// What an element's own values say of how it draws its words.
pub(super) struct OwnWords<'v> {
    /// Its `font-size`, as written; none where its style sets none.
    pub(super) font_size: Option<&'v str>,
    /// It is raised above its line (`vertical-align`).
    pub(super) raised: bool,
}

/// What an element's values say of how it draws its words.
pub(super) fn own<'v>(values: &Values<'v>) -> OwnWords<'v> {
    let get = |property: Property| values[property as usize];
    OwnWords {
        font_size: get(Property::FontSize),
        raised: get(Property::VerticalAlign).is_some_and(is_raising_align),
    }
}

/// The font size, CSS px, that `value` sets an element to, given its parent's (`parent_px`) and the
/// root's (`root_px`, for `rem`).
pub(super) fn font_px_of(
    value: Option<&str>,
    parent_px: Option<f32>,
    root_px: Option<f32>,
) -> Option<f32> {
    let value = match value {
        None | Some("inherit" | "unset") => return parent_px,
        Some("initial") => return Some(MEDIUM_FONT_PX),
        Some(value) => value,
    };
    if let Some(&(_, px)) = FONT_SIZE_KEYWORDS.iter().find(|(name, _)| *name == value) {
        return Some(px);
    }
    match value {
        "smaller" => return parent_px.map(|px| px / RELATIVE_FONT_RATIO),
        "larger" => return parent_px.map(|px| px * RELATIVE_FONT_RATIO),
        _ => {}
    }
    let (size, unit) = dimension_of(value)?;
    if size < 0.0 {
        return None;
    }
    match unit.as_str() {
        "px" => Some(size),
        "pt" => Some(size * 4.0 / 3.0),
        "rem" => root_px.map(|px| size * px),
        "em" => parent_px.map(|px| size * px),
        "%" => parent_px.map(|px| size * px / 100.0),
        _ => None,
    }
}

/// Whether a `vertical-align` value raises its element above its line.
fn is_raising_align(value: &str) -> bool {
    RAISING_ALIGN_KEYWORDS.contains(&value)
        || dimension_of(value).is_some_and(|(number, unit)| !unit.is_empty() && number > 0.0)
}

/// A value that is one number, with its unit lower-cased.
pub(super) fn dimension_of(value: &str) -> Option<(f32, String)> {
    let mut input = Parser::new(value);
    input.skip_whitespace();
    let start = input.position();
    let token = input.next().ok()?.clone();
    let number = number_of(input.slice_from(start)) as f32;
    if input.next().is_ok() || number.is_nan() {
        return None;
    }
    match token {
        Token::Dimension { unit, .. } => Some((number, unit.to_ascii_lowercase())),
        Token::Percentage { .. } => Some((number, "%".to_string())),
        Token::Number { .. } => Some((number, String::new())),
        _ => None,
    }
}
