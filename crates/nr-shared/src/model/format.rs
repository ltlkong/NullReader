//! Formats: what a caller can request for a page.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::name::open_name;

open_name! {
    /// The name of a format (`content`, `screenshot`, ...), as its producer declared it.
    Format, "format"
}

impl Format {
    /// Encode a list for a header value: `a,b`.
    pub fn join(formats: &[Format]) -> String {
        formats
            .iter()
            .map(Format::as_str)
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Decode a comma-separated list; empty items are skipped.
    ///
    /// # Errors
    /// The message of the first item that is not a valid format name ([`Format::parse`]).
    pub fn parse_list(raw: &str) -> Result<Vec<Format>, String> {
        raw.split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Format::parse)
            .collect()
    }
}

/// A format with the properties of its files, as the producer that outputs it declares it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(try_from = "SpecWire")]
pub struct FormatSpec {
    /// The format's name.
    pub format: Format,
    /// The extension of its stored files, the end of their storage keys.
    #[cfg_attr(feature = "openapi", schema(value_type = String, example = "txt"))]
    pub extension: Cow<'static, str>,
    /// The `Content-Type` its files are served with.
    #[cfg_attr(feature = "openapi", schema(value_type = String, example = "text/plain; charset=utf-8"))]
    pub content_type: Cow<'static, str>,
    /// Whether its files are text (as opposed to binary, like an image).
    pub text: bool,
    /// Whether making it reads how the page looks: a step that delivers the page hands its
    /// producer the style sheets the page links to (`Step::sheets`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub looks: bool,
}

const fn valid_extension(ext: &str) -> bool {
    let b = ext.as_bytes();
    if b.is_empty() || b.len() > 16 {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        if !(b[i].is_ascii_lowercase() || b[i].is_ascii_digit()) {
            return false;
        }
        i += 1;
    }
    true
}

/// Printable ASCII, as a header value must be.
const fn valid_content_type(ct: &str) -> bool {
    let b = ct.as_bytes();
    if b.is_empty() || b.len() > 128 {
        return false;
    }
    let mut i = 0;
    while i < b.len() {
        if !(b[i] >= 0x20 && b[i] < 0x7f) {
            return false;
        }
        i += 1;
    }
    true
}

impl FormatSpec {
    /// A format declared in the code.
    ///
    /// # Panics
    /// When `format` is not a valid name, `extension` is not 1 to 16 lowercase letters and digits,
    /// or `content_type` is not 1 to 128 printable ASCII characters.
    pub const fn new(
        format: &'static str,
        extension: &'static str,
        content_type: &'static str,
        text: bool,
    ) -> Self {
        assert!(valid_extension(extension), "not a valid extension");
        assert!(valid_content_type(content_type), "not a valid content type");
        Self {
            format: Format::from_static(format),
            extension: Cow::Borrowed(extension),
            content_type: Cow::Borrowed(content_type),
            text,
            looks: false,
        }
    }

    /// The same, made by reading how the page looks.
    #[must_use]
    pub const fn reading_looks(mut self) -> Self {
        self.looks = true;
        self
    }
}

/// As read from the wire, before its parts are checked.
#[derive(Deserialize)]
struct SpecWire {
    format: Format,
    extension: String,
    content_type: String,
    text: bool,
    #[serde(default)]
    looks: bool,
}

impl TryFrom<SpecWire> for FormatSpec {
    type Error = String;

    fn try_from(w: SpecWire) -> Result<Self, String> {
        if !valid_extension(&w.extension) {
            return Err(format!(
                "format `{}`: extension `{}` must be 1 to 16 lowercase letters and digits",
                w.format, w.extension
            ));
        }
        if !valid_content_type(&w.content_type) {
            return Err(format!(
                "format `{}`: content type `{}` is not a header value",
                w.format, w.content_type
            ));
        }
        Ok(Self {
            format: w.format,
            extension: Cow::Owned(w.extension),
            content_type: Cow::Owned(w.content_type),
            text: w.text,
            looks: w.looks,
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/model/format.rs"]
mod tests;
