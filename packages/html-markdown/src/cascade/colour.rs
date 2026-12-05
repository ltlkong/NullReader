//! A CSS colour read by `csscolorparser` (only named here).

use std::fmt::Write;

use cssparser::{Parser, Token};

/// A colour in sRGB: each channel and its alpha a byte.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Colour {
    /// Red, 0 to 255.
    pub red: u8,
    /// Green, 0 to 255.
    pub green: u8,
    /// Blue, 0 to 255.
    pub blue: u8,
    /// How opaque it is: 0 draws nothing, 255 hides what is under it.
    pub alpha: u8,
}

impl Colour {
    /// Black, opaque: the colour a page's words are drawn in where its style names none.
    pub(super) const BLACK: Self = Self {
        red: 0,
        green: 0,
        blue: 0,
        alpha: 255,
    };

    /// `transparent`: a background a page's style paints none of.
    pub(super) const TRANSPARENT: Self = Self {
        red: 0,
        green: 0,
        blue: 0,
        alpha: 0,
    };

    /// The colour a CSS colour value names (see the module's comment); none for any other value.
    ///
    /// # Examples
    ///
    /// ```
    /// use html_markdown::Colour;
    ///
    /// let teal = Colour::parse("rgb(0 128 128 / 50%)").unwrap();
    /// assert_eq!(teal.hex(), "#00808080");
    /// assert_eq!(Colour::parse("currentcolor"), None);
    /// ```
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        if !value.starts_with('#') && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let function = value.split('(').next().unwrap_or("").trim();
        if function.eq_ignore_ascii_case("hsv") || function.eq_ignore_ascii_case("hsva") {
            return None;
        }
        let [red, green, blue, alpha] = csscolorparser::parse(value).ok()?.clamp().to_rgba8();
        Some(Self {
            red,
            green,
            blue,
            alpha,
        })
    }

    /// As hex: `#rrggbb`, or `#rrggbbaa` where it is not opaque.
    pub fn hex(&self) -> String {
        let mut hex = format!("#{:02x}{:02x}{:02x}", self.red, self.green, self.blue);
        if self.alpha != u8::MAX {
            let _ = write!(hex, "{:02x}", self.alpha);
        }
        hex
    }

    /// Whether it draws nothing: its alpha is 0.
    pub fn is_transparent(&self) -> bool {
        self.alpha == 0
    }
}

/// Whether a background's value paints.
pub(crate) fn paints(value: &str) -> bool {
    !matches!(
        value,
        "none" | "initial" | "inherit" | "unset" | "revert" | "revert-layer"
    ) && !Colour::parse(value).is_some_and(|colour| colour.is_transparent())
}

/// The words of the `background` shorthand that name no colour.
const BACKGROUND_KEYWORDS: [&str; 22] = [
    "left",
    "right",
    "top",
    "bottom",
    "center",
    "auto",
    "cover",
    "contain",
    "none",
    "repeat",
    "repeat-x",
    "repeat-y",
    "no-repeat",
    "space",
    "round",
    "scroll",
    "fixed",
    "local",
    "border-box",
    "padding-box",
    "content-box",
    "text",
];

/// The functions that draw an image (CSS Images 3 and 4): a background holding one paints.
fn is_image_function(name: &str) -> bool {
    matches!(
        name,
        "url"
            | "linear-gradient"
            | "radial-gradient"
            | "conic-gradient"
            | "repeating-linear-gradient"
            | "repeating-radial-gradient"
            | "repeating-conic-gradient"
            | "image-set"
            | "-webkit-image-set"
            | "image"
            | "cross-fade"
            | "element"
            | "paint"
    )
}

/// The colour and the image the `background` shorthand sets, as CSS has it.
pub(crate) fn background_longhands(value: &str) -> (&str, &str) {
    let mut input = Parser::new(value);
    let mut colour = "transparent";
    let mut image = false;
    loop {
        input.skip_whitespace();
        let start = input.position();
        let Ok(token) = input.next() else {
            break;
        };
        let names_colour = match token.clone() {
            Token::UnquotedUrl(_) => {
                image = true;
                false
            }
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
                skip_block(&mut input);
                if is_image_function(&name) {
                    image = true;
                    false
                } else {
                    true
                }
            }
            Token::ParenthesisBlock | Token::SquareBracketBlock | Token::CurlyBracketBlock => {
                skip_block(&mut input);
                false
            }
            Token::Ident(name) => {
                !BACKGROUND_KEYWORDS.contains(&name.to_ascii_lowercase().as_str())
            }
            Token::Hash(_) | Token::IDHash(_) => true,
            _ => false,
        };
        if names_colour {
            colour = input.slice_from(start).trim();
        }
    }
    (colour, if image { value } else { "none" })
}

/// What the block just opened holds, passed over.
fn skip_block(input: &mut Parser<'_>) {
    let _ = input.parse_nested_block(|inner| {
        while inner.next().is_ok() {}
        Ok::<_, cssparser::ParseError<()>>(())
    });
}
