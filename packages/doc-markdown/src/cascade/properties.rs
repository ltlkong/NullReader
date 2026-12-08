//! The properties the cascade weighs, and the shorthands that set them.

use super::colour::background_longhands;
use crate::read::style::{Case, Declaration};

/// The properties the cascade weighs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Property {
    Display,
    Visibility,
    ContentVisibility,
    Opacity,
    Position,
    Inset,
    Top,
    Right,
    Bottom,
    Left,
    Float,
    Clear,
    Width,
    Height,
    Overflow,
    OverflowX,
    OverflowY,
    Clip,
    ClipPath,
    FlexDirection,
    FlexWrap,
    FlexBasis,
    WebkitBoxOrient,
    GridTemplateColumns,
    GridAutoFlow,
    GridColumnStart,
    GridColumnEnd,
    GridRowStart,
    FontSize,
    VerticalAlign,
    BackgroundColor,
    BackgroundImage,
}

impl Property {
    /// How many properties are weighed.
    pub(super) const COUNT: usize = 32;

    /// The properties by name.
    const NAMES: [(&str, Property); Property::COUNT] = [
        ("display", Property::Display),
        ("visibility", Property::Visibility),
        ("content-visibility", Property::ContentVisibility),
        ("opacity", Property::Opacity),
        ("position", Property::Position),
        ("inset", Property::Inset),
        ("top", Property::Top),
        ("right", Property::Right),
        ("bottom", Property::Bottom),
        ("left", Property::Left),
        ("float", Property::Float),
        ("clear", Property::Clear),
        ("width", Property::Width),
        ("height", Property::Height),
        ("overflow", Property::Overflow),
        ("overflow-x", Property::OverflowX),
        ("overflow-y", Property::OverflowY),
        ("clip", Property::Clip),
        ("clip-path", Property::ClipPath),
        ("flex-direction", Property::FlexDirection),
        ("flex-wrap", Property::FlexWrap),
        ("flex-basis", Property::FlexBasis),
        ("-webkit-box-orient", Property::WebkitBoxOrient),
        ("grid-template-columns", Property::GridTemplateColumns),
        ("grid-auto-flow", Property::GridAutoFlow),
        ("grid-column-start", Property::GridColumnStart),
        ("grid-column-end", Property::GridColumnEnd),
        ("grid-row-start", Property::GridRowStart),
        ("font-size", Property::FontSize),
        ("vertical-align", Property::VerticalAlign),
        ("background-color", Property::BackgroundColor),
        ("background-image", Property::BackgroundImage),
    ];
}

/// What a declaration's name names: a property weighed, or a shorthand that sets some.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Named {
    Weighed(Property),
    /// `flex`: its basis.
    Flex,
    /// `flex-flow`: the direction and the wrapping.
    FlexFlow,
    /// `grid-template`: the columns.
    GridTemplate,
    /// `grid`: the auto flow and the columns.
    Grid,
    /// `grid-column`: its start and end.
    GridColumn,
    /// `grid-row` and `grid-area`: the row's start.
    GridRow,
    /// `background`: the colour and the image.
    Background,
}

impl Named {
    /// What a declaration's name names, in any case.
    pub(super) fn of(name: &str) -> Option<Self> {
        const SHORTHANDS: [(&str, Named); 8] = [
            ("flex", Named::Flex),
            ("flex-flow", Named::FlexFlow),
            ("grid-template", Named::GridTemplate),
            ("grid", Named::Grid),
            ("grid-column", Named::GridColumn),
            ("grid-row", Named::GridRow),
            ("grid-area", Named::GridRow),
            ("background", Named::Background),
        ];
        Property::NAMES
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|&(_, property)| Named::Weighed(property))
            .or_else(|| {
                SHORTHANDS
                    .iter()
                    .find(|(known, _)| known.eq_ignore_ascii_case(name))
                    .map(|&(_, named)| named)
            })
    }
}

/// A value that sets a property to itself whatever it is: a shorthand's longhands are each set so.
fn is_global(value: &str) -> bool {
    matches!(
        value,
        "inherit" | "initial" | "unset" | "revert" | "revert-layer"
    )
}

/// A value's words, split at white space outside brackets (`minmax(0, 1fr) 2fr`: two).
fn words_of(value: &str) -> Vec<&str> {
    let mut words = Vec::new();
    let mut depth = 0usize;
    let mut start = None;
    for (at, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if c.is_ascii_whitespace() && depth == 0 {
            if let Some(from) = start.take() {
                words.push(&value[from..at]);
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    if let Some(from) = start {
        words.push(&value[from..]);
    }
    words
}

/// The basis `flex` sets (CSS Flexbox 1, 7.1.1).
fn flex_basis_of(value: &str) -> &str {
    if matches!(value, "auto" | "none") {
        return "auto";
    }
    words_of(value)
        .into_iter()
        .find(|word| word.parse::<f64>().is_err())
        .unwrap_or("0%")
}

/// The declarations of weighed properties a declaration sets, put on `into`.
pub(super) fn weighed(declaration: Declaration<Named>, into: &mut Vec<Declaration<Property>>) {
    let value = &*declaration.text;
    let global = is_global(value);
    let mut set = |property: Property, text: &str| into.push(declaration.longhand(property, text));
    match declaration.property {
        Named::Weighed(property) => set(property, value),
        Named::Flex => set(
            Property::FlexBasis,
            if global { value } else { flex_basis_of(value) },
        ),
        Named::FlexFlow if global => {
            set(Property::FlexDirection, value);
            set(Property::FlexWrap, value);
        }
        Named::FlexFlow => {
            let words = words_of(value);
            let find = |known: &[&str], initial: &'static str| {
                words
                    .iter()
                    .copied()
                    .find(|word| known.contains(word))
                    .unwrap_or(initial)
            };
            set(
                Property::FlexDirection,
                find(&["row", "row-reverse", "column", "column-reverse"], "row"),
            );
            set(
                Property::FlexWrap,
                find(&["nowrap", "wrap", "wrap-reverse"], "nowrap"),
            );
        }
        Named::GridTemplate => set(
            Property::GridTemplateColumns,
            if global {
                value
            } else {
                value
                    .split_once('/')
                    .map_or("none", |(_, columns)| columns.trim())
            },
        ),
        Named::Grid if global => {
            set(Property::GridAutoFlow, value);
            set(Property::GridTemplateColumns, value);
        }
        // CSS Grid 2, 7.8: `auto-flow` before the `/` flows by row, after it by column.
        Named::Grid => {
            let (rows, columns) = match value.split_once('/') {
                Some((rows, columns)) => (rows.trim(), Some(columns.trim())),
                None => (value.trim(), None),
            };
            let auto_flow = |side: &str| words_of(side).contains(&"auto-flow");
            if !auto_flow(rows) && columns.is_some_and(auto_flow) {
                set(Property::GridAutoFlow, "column");
                set(Property::GridTemplateColumns, "none");
            } else {
                set(Property::GridAutoFlow, "row");
                set(Property::GridTemplateColumns, columns.unwrap_or("none"));
            }
        }
        Named::GridColumn => {
            let (start, end) = value
                .split_once('/')
                .map_or((value, "auto"), |(start, end)| (start.trim(), end.trim()));
            set(Property::GridColumnStart, start);
            set(Property::GridColumnEnd, end);
        }
        Named::GridRow => set(
            Property::GridRowStart,
            value
                .split_once('/')
                .map_or(value, |(start, _)| start.trim()),
        ),
        Named::Background if global => {
            set(Property::BackgroundColor, value);
            set(Property::BackgroundImage, value);
        }
        Named::Background => {
            let (colour, image) = background_longhands(value);
            set(Property::BackgroundColor, colour);
            set(Property::BackgroundImage, image);
        }
    }
}

/// The weighed declarations of a `style` attribute's text, shorthands as their longhands, in its
/// order.
pub(super) fn of_attribute(css: &str) -> Vec<Declaration<Property>> {
    let mut weighed_ones = Vec::new();
    for declaration in crate::read::style::declarations_of(css, Named::of, Case::Lower) {
        weighed(declaration, &mut weighed_ones);
    }
    weighed_ones
}
