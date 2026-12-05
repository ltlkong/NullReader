//! What an element's own cascaded values say of its box.

use std::sync::LazyLock;

use cssparser::{ParseError, Parser, Token};
use regex::Regex;

use super::Values;
use super::properties::Property;

/// How an element sits by its values.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Flow {
    /// Within its line, as its text.
    Inline,
    /// A block.
    Block,
}

/// A side an element floats to or clears; the logical sides as a page written left to right has
/// them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Side {
    Left,
    Right,
}

/// The floats before an element that it starts below.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Clear {
    Side(Side),
    Both,
}

/// How many of its items a container sets side by side in one line.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PerLine {
    /// All of them: a flex row, a grid of an automatic count of columns.
    Every,
    /// As many as a grid's template's columns.
    Columns(u32),
}

/// What an element's own values say of its box.
#[derive(Clone, Copy, Default)]
pub(super) struct OwnBox {
    pub(super) flow: Option<Flow>,
    /// It makes each of its children a box of its own: a flex or grid container, inline or not.
    pub(super) boxes_items: bool,
    /// It is drawn as a box within its line (`inline-block`, `inline-flex`).
    pub(super) inline_box: bool,
    /// It draws no box of its own (`display: contents`).
    pub(super) boxless: bool,
    pub(super) float: Option<Side>,
    pub(super) clear: Option<Clear>,
    pub(super) per_line: Option<PerLine>,
    /// Its items wrap onto further lines where they do not fit one.
    pub(super) wraps_items: bool,
    /// It is set to fill its line's width: an item so stands in a line alone.
    pub(super) fills_line: bool,
    /// It places itself in its grid (`grid-column`, `grid-row`), not in its source's order.
    pub(super) places_itself: bool,
    /// It is set over the whole of the box it is positioned in.
    pub(super) covers: bool,
    /// It is placed: out of its line (absolutely, fixed) or by an offset.
    pub(super) placed: bool,
}

/// The values of `display` that make a block.
static BLOCK_DISPLAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:block|flex|grid|list-item|flow-root|table(?:-[a-z-]+)?|-webkit-box|-webkit-flex|-ms-flexbox|-ms-grid|block\s.*)$",
    )
    .expect("the block displays compile")
});

/// The values of `display` that keep an element in its line as its text.
static INLINE_DISPLAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:inline|inline flow|initial)$").expect("compiles"));

/// The values of `display` that make each child a box of its own.
static ITEM_BOXING_DISPLAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:(?:inline-)?(?:flex|grid)|-webkit-(?:inline-)?(?:box|flex)|-ms-(?:inline-)?(?:flexbox|grid))$",
    )
    .expect("compiles")
});

/// The values of `display` that draw an element as a box within its line.
static INLINE_BOX_DISPLAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:inline-(?:block|flex|grid|table)|inline\s+flow-root)$").expect("compiles")
});

/// The values of `display` of a flex container, whose items stand in a row unless its direction is
/// a column.
static FLEX_DISPLAY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:inline-)?flex|-webkit-(?:inline-)?flex|-ms-(?:inline-)?flexbox)$")
        .expect("compiles")
});

/// The old flexbox's `display` (`-webkit-box`), whose items stand in a row unless it is oriented
/// vertically.
static OLD_FLEX_DISPLAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^-webkit-(?:inline-)?box$").expect("compiles"));

/// The values of `display` of a grid container, whose items stand in its template's columns.
static GRID_DISPLAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:(?:inline-)?grid|-ms-(?:inline-)?grid)$").expect("compiles"));

/// A length as wide or as high as the box an element is positioned in.
static WHOLE_LENGTH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^100(?:\.0+)?%$").expect("compiles"));

/// An `inset` that sets every edge of an element on the edges of the box it is positioned in (`0`,
/// `0 0`, `0px`).
static NO_INSET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:0(?:px|%)?\s*){1,4}$").expect("compiles"));

/// Whether an element is positioned out of its line (absolutely, fixed).
pub(super) fn is_over_page(values: &Values<'_>) -> bool {
    matches!(
        values[Property::Position as usize],
        Some("absolute" | "fixed")
    )
}

/// The side a value of `float` or `clear` names; none for another.
fn side_of(value: Option<&str>) -> Option<Side> {
    match value {
        Some("left" | "inline-start") => Some(Side::Left),
        Some("right" | "inline-end") => Some(Side::Right),
        _ => None,
    }
}

/// How an element sits by its values.
pub(super) fn flow_of(values: &Values<'_>) -> Option<Flow> {
    let display = values[Property::Display as usize];
    let out_of_line = is_over_page(values) || side_of(values[Property::Float as usize]).is_some();
    match display {
        Some(display) if BLOCK_DISPLAY.is_match(display) => Some(Flow::Block),
        Some(display) if INLINE_DISPLAY.is_match(display) => Some(if out_of_line {
            Flow::Block
        } else {
            Flow::Inline
        }),
        _ => out_of_line.then_some(Flow::Block),
    }
}

/// What an element's own values say of its box.
pub(super) fn own(values: &Values<'_>) -> OwnBox {
    let get = |property: Property| values[property as usize];
    let display = get(Property::Display).unwrap_or("");
    let covers = is_over_page(values)
        && (NO_INSET.is_match(get(Property::Inset).unwrap_or(""))
            || (WHOLE_LENGTH.is_match(get(Property::Width).unwrap_or(""))
                && WHOLE_LENGTH.is_match(get(Property::Height).unwrap_or(""))));
    OwnBox {
        flow: flow_of(values),
        boxes_items: ITEM_BOXING_DISPLAY.is_match(display),
        inline_box: INLINE_BOX_DISPLAY.is_match(display),
        boxless: display == "contents",
        float: side_of(get(Property::Float)),
        clear: match get(Property::Clear) {
            Some("both") => Some(Clear::Both),
            other => side_of(other).map(Clear::Side),
        },
        per_line: per_line_of(values),
        wraps_items: matches!(get(Property::FlexWrap), Some("wrap" | "wrap-reverse")),
        fills_line: get(Property::Width) == Some("100%")
            || get(Property::FlexBasis) == Some("100%"),
        places_itself: [
            Property::GridColumnStart,
            Property::GridColumnEnd,
            Property::GridRowStart,
        ]
        .into_iter()
        .any(|property| get(property).unwrap_or("auto") != "auto"),
        covers,
        placed: is_over_page(values)
            || [
                Property::Inset,
                Property::Top,
                Property::Right,
                Property::Bottom,
                Property::Left,
            ]
            .into_iter()
            .any(|property| get(property).is_some()),
    }
}

/// How many items an element sets side by side in a line by its values.
fn per_line_of(values: &Values<'_>) -> Option<PerLine> {
    let get = |property: Property| values[property as usize];
    let display = get(Property::Display).unwrap_or("");
    let has_word = |value: Option<&str>, word: &str| {
        value.is_some_and(|value| {
            value
                .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
                .any(|part| part == word)
        })
    };
    if FLEX_DISPLAY.is_match(display) {
        return (!has_word(get(Property::FlexDirection), "column")
            && !has_word(get(Property::FlexDirection), "column-reverse"))
        .then_some(PerLine::Every);
    }
    if OLD_FLEX_DISPLAY.is_match(display) {
        return (get(Property::WebkitBoxOrient) != Some("vertical")).then_some(PerLine::Every);
    }
    if !GRID_DISPLAY.is_match(display) || has_word(get(Property::GridAutoFlow), "column") {
        return None;
    }
    match column_tracks_of(get(Property::GridTemplateColumns)?) {
        Some(Tracks::Auto) => Some(PerLine::Every),
        Some(Tracks::Count(count)) if count > 1 => Some(PerLine::Columns(count)),
        _ => None,
    }
}

/// How many column tracks a grid's template counts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tracks {
    /// An `auto-fill` or `auto-fit` repeat: the layout's count.
    Auto,
    Count(u32),
}

impl Tracks {
    fn plus(self, other: Self) -> Self {
        match (self, other) {
            (Tracks::Count(one), Tracks::Count(two)) => Tracks::Count(one.saturating_add(two)),
            _ => Tracks::Auto,
        }
    }
}

/// The column tracks a grid template's column list counts, read off its tokens.
fn column_tracks_of(value: &str) -> Option<Tracks> {
    tracks_in(&mut Parser::new(value))
}

/// The tracks of the tokens left in `input` (`column_tracks_of`).
fn tracks_in(input: &mut Parser<'_>) -> Option<Tracks> {
    let mut tracks = Tracks::Count(0);
    while let Ok(token) = input.next() {
        match token.clone() {
            Token::Ident(word) => {
                if ["none", "subgrid", "masonry"]
                    .iter()
                    .any(|known| word.eq_ignore_ascii_case(known))
                {
                    return None;
                }
                tracks = tracks.plus(Tracks::Count(1));
            }
            Token::Number { .. } | Token::Percentage { .. } | Token::Dimension { .. } => {
                tracks = tracks.plus(Tracks::Count(1));
            }
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
                if name == "repeat" {
                    let repeated = input
                        .parse_nested_block(|inner| Ok::<_, ParseError<()>>(repeated_tracks(inner)))
                        .unwrap_or(Tracks::Count(1));
                    tracks = tracks.plus(repeated);
                } else if matches!(
                    name.as_str(),
                    "minmax" | "fit-content" | "calc" | "min" | "max" | "clamp"
                ) {
                    tracks = tracks.plus(Tracks::Count(1));
                } else {
                    return None;
                }
            }
            _ => {}
        }
    }
    Some(tracks)
}

/// The tracks a `repeat()`'s arguments (`3, 1fr 2fr`) make.
fn repeated_tracks(input: &mut Parser<'_>) -> Tracks {
    let count = match input.next() {
        Ok(Token::Ident(word))
            if word.eq_ignore_ascii_case("auto-fill") || word.eq_ignore_ascii_case("auto-fit") =>
        {
            return if skip_to_comma(input) {
                Tracks::Auto
            } else {
                Tracks::Count(1)
            };
        }
        Ok(Token::Number {
            int_value: Some(count),
            ..
        }) => u32::try_from(*count).unwrap_or(0),
        _ => {
            return Tracks::Count(1);
        }
    };
    if !skip_to_comma(input) {
        return Tracks::Count(1);
    }
    match tracks_in(input).unwrap_or(Tracks::Count(1)) {
        Tracks::Count(inner) => Tracks::Count(count.saturating_mul(inner)),
        Tracks::Auto => Tracks::Auto,
    }
}

/// Reads `input` past its next comma; whether there was one.
fn skip_to_comma(input: &mut Parser<'_>) -> bool {
    while let Ok(token) = input.next() {
        if matches!(token, Token::Comma) {
            return true;
        }
    }
    false
}
