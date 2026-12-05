//! How an element looks per the cascade, without layout ([`Look`]).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use cssparser::{Parser, Token};

use super::Weighed;
use super::colour::Colour;
use super::colour::background_longhands;
use super::sheets::{self, Sheet, rest_of};
use super::variables::Variables;
use super::words::{self, dimension_of};
use crate::read::style::{self, Case, Declaration};

/// A browser's own sheet of the properties a look reads.
const AGENT_SHEET: &str = "
a:link, area:link { color: #0000ee }
h1 { font-size: 2em; font-weight: bold }
h2 { font-size: 1.5em; font-weight: bold }
h3 { font-size: 1.17em; font-weight: bold }
h4 { font-size: 1em; font-weight: bold }
h5 { font-size: 0.83em; font-weight: bold }
h6 { font-size: 0.67em; font-weight: bold }
b, strong { font-weight: bolder }
th { font-weight: bold }
small, sub, sup { font-size: smaller }
big { font-size: larger }
code, kbd, samp, tt, pre, listing, plaintext, xmp { font-family: monospace }
mark { background-color: yellow; color: black }
input, textarea, select, button {
  color: black;
  background-color: white;
  font-family: initial;
  font-size: 13.333333px;
  font-weight: normal;
}
button, input[type=button i], input[type=submit i], input[type=reset i] { background-color: #efefef }
";

/// The browser's own sheet, read once.
static AGENT_SHEETS: LazyLock<[Sheet; 1]> = LazyLock::new(|| [sheets::read(AGENT_SHEET, true)]);

/// The browser's own sheet, as the cascade reads sheets.
pub(super) fn agent_sheets() -> &'static [Sheet] {
    &*AGENT_SHEETS
}

/// A property a look reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Seen {
    Color,
    Background,
    FontFamily,
    FontSize,
    FontWeight,
}

impl Seen {
    /// How many are read.
    const COUNT: usize = 5;
}

/// What a declaration a look reads sets.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(super) enum Looked {
    /// A property a look reads, by its own declaration.
    Own(Seen),
    /// `background`: the colour.
    Background,
    /// `font`: the family, the size and the weight.
    Font,
    /// A custom property, by its name as written.
    Custom(Box<str>),
}

impl Looked {
    /// What a declaration's name names, a property's in any case, a custom property's (`--*`) in
    /// its case.
    pub(super) fn of(name: &str) -> Option<Self> {
        if name.starts_with("--") {
            return Some(Self::Custom(name.into()));
        }
        Some(match name.to_ascii_lowercase().as_str() {
            "color" => Self::Own(Seen::Color),
            "background-color" => Self::Own(Seen::Background),
            "font-family" => Self::Own(Seen::FontFamily),
            "font-size" => Self::Own(Seen::FontSize),
            "font-weight" => Self::Own(Seen::FontWeight),
            "background" => Self::Background,
            "font" => Self::Font,
            _ => return None,
        })
    }
}

/// The declarations of a look's properties in a `style` attribute, as written, in its order.
pub(super) fn of_attribute(css: &str) -> Vec<Declaration<Looked>> {
    style::declarations_of(css, Looked::of, Case::Written)
}

/// A CSS-wide keyword.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Keyword {
    Inherit,
    Initial,
    Unset,
    /// `revert` and `revert-layer`.
    Revert,
}

/// The CSS-wide keyword a value is, in any case; none for any other value.
pub(super) fn keyword(value: &str) -> Option<Keyword> {
    let value = value.trim();
    [
        ("inherit", Keyword::Inherit),
        ("initial", Keyword::Initial),
        ("unset", Keyword::Unset),
        ("revert", Keyword::Revert),
        ("revert-layer", Keyword::Revert),
    ]
    .into_iter()
    .find(|(name, _)| value.eq_ignore_ascii_case(name))
    .map(|(_, keyword)| keyword)
}

/// How a winning declaration sets a property a look reads.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Via {
    Own,
    Background,
    Font,
}

/// A winning declaration of a property a look reads.
#[derive(Clone, Copy)]
struct Won<'v> {
    weighed: Weighed<'v>,
    via: Via,
}

/// The declarations of the look's properties offered for one element, the strongest of each held.
pub(super) struct Offered<'v> {
    page: [Option<Won<'v>>; Seen::COUNT],
    agent: [Option<Won<'v>>; Seen::COUNT],
    custom: HashMap<&'v str, Weighed<'v>>,
}

impl Default for Offered<'_> {
    fn default() -> Self {
        Self {
            page: [None; Seen::COUNT],
            agent: [None; Seen::COUNT],
            custom: HashMap::new(),
        }
    }
}

impl<'v> Offered<'v> {
    /// Offers a declaration of the page's.
    pub(super) fn offer(&mut self, looked: &'v Looked, weighed: Weighed<'v>) {
        if let Looked::Custom(name) = looked {
            let held = self.custom.entry(&**name).or_insert(weighed);
            if weighed.wins(held) {
                *held = weighed;
            }
            return;
        }
        hold_each(&mut self.page, looked, weighed);
    }

    /// Offers a declaration of the browser's own sheet, which is held apart from the page's.
    pub(super) fn offer_agent(&mut self, looked: &'v Looked, weighed: Weighed<'v>) {
        hold_each(&mut self.agent, looked, weighed);
    }

    /// Whether the element declares a custom property.
    pub(super) fn declares_custom(&self) -> bool {
        !self.custom.is_empty()
    }

    /// The value each custom property the element declares is declared with, by its name.
    pub(super) fn custom(&self) -> HashMap<&'v str, &'v str> {
        self.custom
            .iter()
            .map(|(&name, weighed)| (name, weighed.value))
            .collect()
    }

    /// The declaration that sets `seen`: the page's, but the browser's own where the page's is
    /// `revert`.
    fn winner(&self, seen: Seen) -> Option<Won<'v>> {
        match self.page[seen as usize] {
            Some(won) if keyword(won.weighed.value) != Some(Keyword::Revert) => Some(won),
            _ => self.agent[seen as usize],
        }
    }
}

/// Holds a declaration of a look's property for each property it sets where it wins over the one
/// held.
fn hold_each<'v>(held: &mut [Option<Won<'v>>; Seen::COUNT], looked: &Looked, weighed: Weighed<'v>) {
    let (sets, via): (&[Seen], Via) = match looked {
        Looked::Own(seen) => (std::slice::from_ref(seen), Via::Own),
        Looked::Background => (&[Seen::Background], Via::Background),
        Looked::Font => (
            &[Seen::FontFamily, Seen::FontSize, Seen::FontWeight],
            Via::Font,
        ),
        Looked::Custom(_) => return,
    };
    for &seen in sets {
        let won = Won { weighed, via };
        let held = &mut held[seen as usize];
        if held
            .as_ref()
            .is_none_or(|holder| won.weighed.wins(&holder.weighed))
        {
            *held = Some(won);
        }
    }
}

/// How an element looks, as a browser's cascade computes it from the page's own style without a
/// layout.
#[derive(Clone, PartialEq, Debug)]
pub struct Look {
    color: Option<Colour>,
    background: Option<Colour>,
    font_families: Rc<[String]>,
    font_size_px: Option<f32>,
    font_weight: Option<f32>,
}

impl Look {
    /// The root's parent's: every property's initial value.
    fn initial() -> Self {
        Self {
            color: Some(Colour::BLACK),
            background: Some(Colour::TRANSPARENT),
            font_families: Rc::from([]),
            font_size_px: Some(words::MEDIUM_FONT_PX),
            font_weight: Some(NORMAL_WEIGHT),
        }
    }

    /// The colour its words are drawn in; none where it cannot be told (a colour mixed, a system
    /// colour).
    pub fn color(&self) -> Option<Colour> {
        self.color
    }

    /// The colour of its background.
    pub fn background(&self) -> Option<Colour> {
        self.background
    }

    /// Its font-family list, a name each, unquoted and unescaped, in the case it is written in.
    pub fn font_families(&self) -> &[String] {
        &self.font_families
    }

    /// Its font's size, CSS px; none where it cannot be told.
    pub fn font_size_px(&self) -> Option<f32> {
        self.font_size_px
    }

    /// Its font's weight, 1 to 1000 (400 normal, 700 bold); none where it cannot be told.
    pub fn font_weight(&self) -> Option<f32> {
        self.font_weight
    }
}

/// The weight of `normal`.
const NORMAL_WEIGHT: f32 = 400.0;

/// The weight of `bold`.
const BOLD_WEIGHT: f32 = 700.0;

/// What a property is given on an element.
enum Given<'t> {
    /// What the parent computed.
    Inherit,
    /// The property's initial value.
    Initial,
    /// Whatever it is where none is given: inherited, or initial for the background.
    Unset,
    /// A value, as written for the property (the part a shorthand gives it), its `var()`
    /// substituted.
    Value(&'t str),
    /// The `font` shorthand's system font, which the browser chooses.
    System,
}

/// How an element looks, given what is offered for it (`offered`), the look of its parent (none for
/// the root), the root's font size (for `rem`), and the custom properties it sees.
pub(super) fn computed(
    offered: &Offered<'_>,
    parent: Option<&Look>,
    root_px: Option<f32>,
    variables: &mut Variables<'_>,
    scope: Option<usize>,
) -> Look {
    let initial = Look::initial();
    let parent = parent.unwrap_or(&initial);
    let mut look = parent.clone();
    for seen in [
        Seen::Color,
        Seen::Background,
        Seen::FontFamily,
        Seen::FontSize,
        Seen::FontWeight,
    ] {
        let won = offered.winner(seen);
        let substituted = won.and_then(|won| variables.substitute(scope, won.weighed.value));
        let given = match (won, &substituted) {
            (Some(won), Some(value)) => given(seen, won.via, value),
            _ => Given::Unset,
        };
        let inherits = seen != Seen::Background;
        let given = match given {
            Given::Unset if inherits => Given::Inherit,
            Given::Unset => Given::Initial,
            given => given,
        };
        match seen {
            Seen::Color => {
                look.color = match given {
                    Given::Initial => initial.color,
                    Given::Value(value) if !value.eq_ignore_ascii_case("currentcolor") => {
                        Colour::parse(value)
                    }
                    _ => parent.color,
                };
            }
            Seen::Background => {
                look.background = match given {
                    Given::Inherit => parent.background,
                    Given::Value(value) if value.eq_ignore_ascii_case("currentcolor") => look.color,
                    Given::Value(value) => Colour::parse(value),
                    _ => initial.background,
                };
            }
            Seen::FontFamily => {
                look.font_families = match given {
                    Given::Initial | Given::System => initial.font_families.clone(),
                    Given::Value(value) => {
                        families_of(value).map_or_else(|| parent.font_families.clone(), Rc::from)
                    }
                    _ => parent.font_families.clone(),
                };
            }
            Seen::FontSize => {
                look.font_size_px = match given {
                    Given::Initial => initial.font_size_px,
                    Given::System => None,
                    Given::Value(value) => words::font_px_of(
                        Some(value.to_ascii_lowercase().as_str()),
                        parent.font_size_px,
                        root_px,
                    ),
                    _ => parent.font_size_px,
                };
            }
            Seen::FontWeight => {
                look.font_weight = match given {
                    Given::Initial => initial.font_weight,
                    Given::System => None,
                    Given::Value(value) => weight_of(value, parent.font_weight),
                    _ => parent.font_weight,
                };
            }
        }
    }
    look
}

/// What a winning declaration, its value substituted (`value`), gives `seen` by the way it sets it
/// (`via`).
fn given(seen: Seen, via: Via, value: &str) -> Given<'_> {
    match keyword(value) {
        Some(Keyword::Inherit) => return Given::Inherit,
        Some(Keyword::Initial) => return Given::Initial,
        Some(Keyword::Unset | Keyword::Revert) => return Given::Unset,
        None => {}
    }
    match via {
        Via::Own => Given::Value(value.trim()),
        Via::Background => Given::Value(background_longhands(value).0),
        Via::Font => match font_of(value) {
            None => Given::Unset,
            Some(Font::System) => Given::System,
            Some(Font::Given {
                weight,
                size,
                family,
            }) => Given::Value(match seen {
                Seen::FontFamily => family,
                Seen::FontSize => size,
                _ => weight,
            }),
        },
    }
}

/// What the `font` shorthand gives.
enum Font<'t> {
    /// A system font (`caption`, `menu`, ...), which the browser chooses.
    System,
    /// Its weight (`normal` where it names none), its size and its family list, each as written.
    Given {
        weight: &'t str,
        size: &'t str,
        family: &'t str,
    },
}

/// The system font keywords of the `font` shorthand.
const SYSTEM_FONTS: [&str; 6] = [
    "caption",
    "icon",
    "menu",
    "message-box",
    "small-caption",
    "status-bar",
];

/// The words of the `font` shorthand that stand before its size and set no weight.
const FONT_WORDS: [&str; 12] = [
    "normal",
    "italic",
    "oblique",
    "small-caps",
    "ultra-condensed",
    "extra-condensed",
    "condensed",
    "semi-condensed",
    "semi-expanded",
    "expanded",
    "extra-expanded",
    "ultra-expanded",
];

/// The units of an angle, which an `oblique` style may name.
const ANGLE_UNITS: [&str; 4] = ["deg", "grad", "rad", "turn"];

/// Whether `unit` is an angle's.
fn is_angle(unit: &str) -> bool {
    ANGLE_UNITS
        .iter()
        .any(|angle| unit.eq_ignore_ascii_case(angle))
}

/// The `font-size` keywords.
const SIZE_WORDS: [&str; 11] = [
    "xx-small",
    "x-small",
    "small",
    "medium",
    "large",
    "x-large",
    "xx-large",
    "xxx-large",
    "smaller",
    "larger",
    "math",
];

/// What the `font` shorthand's value gives (CSS Fonts 4, 2.8).
fn font_of(value: &str) -> Option<Font<'_>> {
    let mut input = Parser::new(value);
    let mut weight = "normal";
    let mut first = true;
    let mut oblique = false;
    let size = loop {
        input.skip_whitespace();
        let start = input.position();
        let token = input.next().ok()?.clone();
        let written = input.slice_from(start);
        let after_oblique = std::mem::take(&mut oblique);
        match token {
            Token::Dimension { unit, .. } if after_oblique && is_angle(&unit) => {}
            Token::Ident(word) => {
                let word = word.to_ascii_lowercase();
                if first && SYSTEM_FONTS.contains(&word.as_str()) {
                    return input.is_exhausted().then_some(Font::System);
                }
                oblique = word == "oblique";
                if matches!(word.as_str(), "bold" | "bolder" | "lighter") {
                    weight = written;
                } else if SIZE_WORDS.contains(&word.as_str()) {
                    break written;
                } else if !FONT_WORDS.contains(&word.as_str()) {
                    return None;
                }
            }
            Token::Number { value, .. } if (1.0..=1000.0).contains(&value) => weight = written,
            Token::Number { .. } | Token::Dimension { .. } | Token::Percentage { .. } => {
                break written;
            }
            Token::Function(_) => {
                let _ = input.parse_nested_block(|inner| {
                    rest_of(inner);
                    Ok::<_, cssparser::ParseError<()>>(())
                });
                break input.slice_from(start);
            }
            _ => return None,
        }
        first = false;
    };
    input.skip_whitespace();
    let state = input.state();
    if matches!(input.next(), Ok(Token::Delim('/'))) {
        // The line height, which no look reads.
        let line_height = input.next().ok()?.clone();
        if matches!(line_height, Token::Function(_)) {
            let _ = input.parse_nested_block(|inner| {
                rest_of(inner);
                Ok::<_, cssparser::ParseError<()>>(())
            });
        }
    } else {
        input.reset(&state);
    }
    let family = rest_of(&mut input).trim();
    (!family.is_empty()).then_some(Font::Given {
        weight,
        size,
        family,
    })
}

/// The family names of a `font-family` list (CSS Fonts 4, 2.1).
fn families_of(value: &str) -> Option<Vec<String>> {
    let mut input = Parser::new(value);
    let mut families = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut quoted: Option<String> = None;
    let mut end_family = |words: &mut Vec<String>, quoted: &mut Option<String>| {
        if quoted.is_none() == words.is_empty() {
            return false;
        }
        families.push(quoted.take().unwrap_or_else(|| words.join(" ")));
        words.clear();
        true
    };
    loop {
        match input.next() {
            Err(_) => break,
            Ok(Token::Ident(word)) if quoted.is_none() => words.push(word.to_string()),
            Ok(Token::QuotedString(name)) if quoted.is_none() && words.is_empty() => {
                quoted = Some(name.to_string());
            }
            Ok(Token::Comma) => {
                if !end_family(&mut words, &mut quoted) {
                    return None;
                }
            }
            Ok(_) => return None,
        }
    }
    end_family(&mut words, &mut quoted).then_some(families)
}

/// The weight a `font-weight` value gives, against its parent's.
fn weight_of(value: &str, parent: Option<f32>) -> Option<f32> {
    match value.to_ascii_lowercase().as_str() {
        "normal" => Some(NORMAL_WEIGHT),
        "bold" => Some(BOLD_WEIGHT),
        "bolder" => parent.map(|parent| match parent {
            p if p < 350.0 => NORMAL_WEIGHT,
            p if p < 550.0 => BOLD_WEIGHT,
            p if p < 900.0 => 900.0,
            p => p,
        }),
        "lighter" => parent.map(|parent| match parent {
            p if p < 100.0 => p,
            p if p < 550.0 => 100.0,
            p if p < 750.0 => NORMAL_WEIGHT,
            _ => BOLD_WEIGHT,
        }),
        _ => dimension_of(value)
            .filter(|(weight, unit)| unit.is_empty() && (1.0..=1000.0).contains(weight))
            .map(|(weight, _)| weight),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/cascade/looks.rs"]
mod tests;
