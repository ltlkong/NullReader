//! Decodes a page's bytes to text as the Encoding Standard and HTML encoding
//! sniffing specify: BOM, then the reply's charset, then a `<meta>` in the
//! first 1,024 bytes, then UTF-8; malformed sequences become U+FFFD. Whole
//! pages via [`decode`], streams via [`Decoding`]. A text file that is no page
//! via [`decode_text`]: BOM, then the reply's charset, then UTF-8, no `<meta>`
//! read.
//!
//! ```
//! use html_encoding::{charset_named, decode};
//!
//! let charset = charset_named("text/html; charset=windows-1251");
//! assert_eq!(charset.as_deref(), Some("windows-1251"));
//! assert_eq!(
//!     decode(b"<p>\xCF\xF0\xE8\xE2\xE5\xF2</p>", charset.as_deref()),
//!     "<p>Привет</p>"
//! );
//! ```

mod prescan;
mod stream;

#[cfg(test)]
#[path = "../tests/unit/lib.rs"]
mod tests;

use std::borrow::Cow;

use encoding_rs::{Encoding, UTF_8};

pub use stream::Decoding;

/// How many of a page's first bytes the prescan reads.
pub const PRESCAN_BYTES: usize = 1024;

/// How a page is read: its encoding, and the byte order mark it opens with (read past, not as
/// text).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Sniffed {
    encoding: &'static Encoding,
    bom: usize,
}

impl Sniffed {
    /// The encoding's name, as the Encoding Standard writes it.
    pub fn name(&self) -> &'static str {
        self.encoding.name()
    }

    /// Whether the page is read as UTF-8.
    pub fn is_utf8(&self) -> bool {
        self.encoding == UTF_8
    }

    /// How many bytes of byte order mark the page opens with.
    pub fn bom(&self) -> usize {
        self.bom
    }

    /// The text of `html`, the page whose first bytes were sniffed.
    pub fn decode<'a>(&self, html: &'a [u8]) -> Cow<'a, str> {
        let html = html.get(self.bom..).unwrap_or_default();
        self.encoding.decode_without_bom_handling(html).0
    }
}

/// How the page whose first bytes are `start` (at least [`PRESCAN_BYTES`] of them, or all of a
/// shorter page) is read, its reply having named `charset` (none when it named none).
pub fn sniff(start: &[u8], charset: Option<&str>) -> Sniffed {
    sniffed(start, charset, || {
        prescan::prescan(&start[..start.len().min(PRESCAN_BYTES)])
    })
}

/// How the bytes `start` begin are read: their byte order mark, else the encoding `charset`
/// labels, else the one `declared` finds in them, else UTF-8.
fn sniffed(
    start: &[u8],
    charset: Option<&str>,
    declared: impl FnOnce() -> Option<&'static Encoding>,
) -> Sniffed {
    if let Some((encoding, bom)) = Encoding::for_bom(start) {
        return Sniffed { encoding, bom };
    }
    let encoding = labelled(charset).or_else(declared).unwrap_or(UTF_8);
    Sniffed { encoding, bom: 0 }
}

/// The text of the page `html`, all of it, its reply having named `charset`.
///
/// # Examples
///
/// ```
/// use html_encoding::decode;
///
/// // By the charset its reply named.
/// assert_eq!(decode(b"caf\xE9", Some("windows-1252")), "café");
/// // Its reply named none: by the `<meta>` in its first 1,024 bytes.
/// assert_eq!(
///     decode(b"<meta charset=\"windows-1252\">caf\xE9", None),
///     "<meta charset=\"windows-1252\">café"
/// );
/// // A byte order mark overrules both, and is not read as text.
/// assert_eq!(decode(b"\xEF\xBB\xBFcaf\xC3\xA9", Some("windows-1252")), "café");
/// ```
pub fn decode<'a>(html: &'a [u8], charset: Option<&str>) -> Cow<'a, str> {
    sniff(html, charset).decode(html)
}

/// The text of a file that is no page (plain text, Markdown, JSON, CSV), all of it, its reply having
/// named `charset`: read by its byte order mark, else that charset, else as UTF-8. Nothing in it is
/// read as a declaration of its encoding, as a page's `<meta>` is.
///
/// # Examples
///
/// ```
/// use html_encoding::decode_text;
///
/// // By the charset its reply named.
/// assert_eq!(decode_text(b"caf\xE9", Some("windows-1252")), "café");
/// // Its reply named none: as UTF-8, whatever `<meta>` it holds.
/// assert_eq!(
///     decode_text(b"<meta charset=\"windows-1252\"> caf\xC3\xA9", None),
///     "<meta charset=\"windows-1252\"> café"
/// );
/// // A byte order mark overrules the charset, and is not read as text.
/// assert_eq!(decode_text(b"\xEF\xBB\xBFcaf\xC3\xA9", Some("windows-1252")), "café");
/// ```
pub fn decode_text<'a>(text: &'a [u8], charset: Option<&str>) -> Cow<'a, str> {
    sniffed(text, charset, || None).decode(text)
}

/// The charset a `Content-Type` names.
pub fn charset_named(content_type: &str) -> Option<String> {
    let named = content_type.parse::<mime::Mime>().ok()?;
    named
        .get_param(mime::CHARSET)
        .map(|charset| charset.as_str().to_string())
        .filter(|charset| !charset.is_empty())
}

/// The encoding `charset` labels.
fn labelled(charset: Option<&str>) -> Option<&'static Encoding> {
    charset.and_then(|label| Encoding::for_label(label.as_bytes()))
}
