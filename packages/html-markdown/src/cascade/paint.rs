//! What an element's own values say it paints without words.

use super::Values;
use super::colour::paints;
use super::properties::Property;
use super::words::dimension_of;

/// A side of a box as its style sets it.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Length {
    /// Its style sets none.
    Unset,
    /// This many CSS px.
    Px(f32),
    /// This many of another unit (`50%`, `2em`).
    Unit(f32),
    /// Set to what tells no number (`auto`, `calc()`, `var()`).
    Other,
}

/// The size of a background an element paints.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct Painted {
    pub(crate) width: Length,
    pub(crate) height: Length,
}

impl Painted {
    /// Whether it draws a bar: its height or its width set as a number with a unit, not below zero.
    pub(crate) fn draws_bar(&self) -> bool {
        [self.width, self.height]
            .into_iter()
            .any(|side| matches!(side, Length::Px(n) | Length::Unit(n) if n >= 0.0))
    }
}

/// What an element's values say it paints; none where it paints no background of its own.
pub(super) fn own(values: &Values<'_>) -> Option<Painted> {
    let get = |property: Property| values[property as usize];
    let painted = |property: Property| get(property).is_some_and(paints);
    (painted(Property::BackgroundColor) || painted(Property::BackgroundImage)).then(|| Painted {
        width: length_of(get(Property::Width)),
        height: length_of(get(Property::Height)),
    })
}

/// A side's length as its value sets it.
fn length_of(value: Option<&str>) -> Length {
    match value.map(dimension_of) {
        None => Length::Unset,
        Some(Some((px, unit))) if unit == "px" || (unit.is_empty() && px == 0.0) => Length::Px(px),
        Some(Some((number, unit))) if !unit.is_empty() => Length::Unit(number),
        Some(_) => Length::Other,
    }
}
