//! The presentational hints of the looks: what a page's markup says of how its elements look by
//! attributes older than CSS (`bgcolor`, `<font color>`, `<body text>`), read as the HTML
//! Standard's rendering section maps them to CSS declarations (HTML, 15.3). A browser weighs them
//! as the page's own, below every rule of its sheets and its `style` attributes, and so does the
//! cascade ([`super::Tier::Hint`]).

use scraper::node::Element;

use super::colour::Colour;

/// The elements whose `bgcolor` sets their background colour (HTML, 15.3.3 and 15.3.8).
const BACKGROUND_COLOURED: [&str; 8] =
    ["body", "table", "thead", "tbody", "tfoot", "tr", "td", "th"];

/// The px of a legacy font size, 1 to 7, as the keywords it maps to are drawn (`x-small` to
/// `xxx-large`; HTML, 15.3.4).
const LEGACY_FONT_PX: [u16; 7] = [10, 13, 16, 18, 24, 32, 48];

/// The declarations, as CSS, the presentational hints of `element` make; `link` is the `link`
/// attribute of the page's `<body>`, the colour of a link it marks. None where it makes none.
pub(super) fn of(element: &Element, link: Option<&str>) -> Option<String> {
    let name = element.name();
    let mut css = String::new();
    let mut declare = |property: &str, value: &str| {
        css.push_str(property);
        css.push(':');
        css.push_str(value);
        css.push(';');
    };
    if BACKGROUND_COLOURED.contains(&name)
        && let Some(colour) = element.attr("bgcolor").and_then(legacy_colour)
    {
        declare("background-color", &colour);
    }
    match name {
        "body" => {
            if let Some(colour) = element.attr("text").and_then(legacy_colour) {
                declare("color", &colour);
            }
        }
        "a" | "area" if element.attr("href").is_some() => {
            if let Some(colour) = link.and_then(legacy_colour) {
                declare("color", &colour);
            }
        }
        "font" => {
            if let Some(colour) = element.attr("color").and_then(legacy_colour) {
                declare("color", &colour);
            }
            if let Some(face) = element.attr("face").filter(|face| !face.trim().is_empty()) {
                declare("font-family", &font_families(face));
            }
            if let Some(px) = element.attr("size").and_then(legacy_font_px) {
                declare("font-size", &format!("{px}px"));
            }
        }
        _ => {}
    }
    (!css.is_empty()).then_some(css)
}

/// The colour a legacy colour value names, as CSS (`#rrggbb`, or the named colour as written),
/// by the HTML Standard's rules for parsing one (2.3.6); none where they fail.
fn legacy_colour(value: &str) -> Option<String> {
    let value = value.trim_matches(|c: char| c.is_ascii_whitespace());
    if value.is_empty() || value.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if value.chars().all(|c| c.is_ascii_alphabetic()) && Colour::parse(value).is_some() {
        return Some(value.to_ascii_lowercase());
    }
    let short = value
        .strip_prefix('#')
        .filter(|hex| hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()));
    if let Some(hex) = short {
        let digit = |c: char| c.to_digit(16).unwrap_or_default() as u8 * 17;
        let mut channels = hex.chars().map(digit);
        let (red, green, blue) = (channels.next()?, channels.next()?, channels.next()?);
        return Some(format!("#{red:02x}{green:02x}{blue:02x}"));
    }
    // A code point past the Basic Multilingual Plane counts as two digits; at most 128 are read.
    let mut digits: Vec<char> = Vec::new();
    for c in value.chars() {
        if u32::from(c) > 0xFFFF {
            digits.extend(['0', '0']);
        } else {
            digits.push(c);
        }
    }
    digits.truncate(128);
    if digits.first() == Some(&'#') {
        digits.remove(0);
    }
    for c in &mut digits {
        if !c.is_ascii_hexdigit() {
            *c = '0';
        }
    }
    while digits.is_empty() || !digits.len().is_multiple_of(3) {
        digits.push('0');
    }
    let mut length = digits.len() / 3;
    let mut components: Vec<&[char]> = digits.chunks(length).collect();
    if length > 8 {
        for component in &mut components {
            *component = &component[length - 8..];
        }
        length = 8;
    }
    while length > 2 && components.iter().all(|component| component[0] == '0') {
        for component in &mut components {
            *component = &component[1..];
        }
        length -= 1;
    }
    let channel = |component: &[char]| {
        let hex: String = component.iter().take(2).collect();
        u8::from_str_radix(&hex, 16).ok()
    };
    let (red, green, blue) = (
        channel(components[0])?,
        channel(components[1])?,
        channel(components[2])?,
    );
    Some(format!("#{red:02x}{green:02x}{blue:02x}"))
}

/// A `<font face>`'s list of families as a `font-family` value: each family quoted but the
/// generic ones.
fn font_families(face: &str) -> String {
    const GENERIC: [&str; 5] = ["serif", "sans-serif", "monospace", "cursive", "fantasy"];
    face.split(',')
        .map(str::trim)
        .filter(|family| !family.is_empty())
        .map(|family| {
            let family = family.trim_matches(['"', '\'']);
            if GENERIC
                .iter()
                .any(|generic| family.eq_ignore_ascii_case(generic))
            {
                family.to_string()
            } else {
                format!("\"{}\"", family.replace(['"', '\\'], ""))
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// The px of a legacy font size (`<font size>`), by the HTML Standard's rules for parsing one
/// (15.3.4); none where they fail.
fn legacy_font_px(value: &str) -> Option<u16> {
    let value = value.trim_matches(|c: char| c.is_ascii_whitespace());
    let (sign, digits) = match value.as_bytes().first()? {
        b'+' => (1, &value[1..]),
        b'-' => (-1, &value[1..]),
        _ => (0, value),
    };
    let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
    let number: i64 = digits.parse().ok()?;
    let size = match sign {
        1 => 3 + number,
        -1 => 3 - number,
        _ => number,
    };
    let size = size.clamp(1, 7) as usize;
    Some(LEGACY_FONT_PX[size - 1])
}

#[cfg(test)]
#[path = "../../tests/unit/cascade/hints.rs"]
mod tests;
