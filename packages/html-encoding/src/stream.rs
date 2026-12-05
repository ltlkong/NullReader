//! A page read as it streams in.

use encoding_rs::{CoderResult, Decoder};

use crate::{PRESCAN_BYTES, Sniffed, labelled, sniff};

/// The longest byte order mark.
const BOM_BYTES: usize = 3;

/// A page decoded as it streams in.
///
/// # Examples
///
/// ```
/// use html_encoding::Decoding;
///
/// let mut decoding = Decoding::new(Some("windows-1252"));
/// let mut text = Vec::new();
/// for piece in [&b"<p>caf"[..], b"\xE9 au lait</p>"] {
///     decoding.feed(piece, &mut |utf8| text.extend_from_slice(utf8));
/// }
/// decoding.end(&mut |utf8| text.extend_from_slice(utf8));
/// assert_eq!(decoding.sniffed().map(|sniffed| sniffed.name()), Some("windows-1252"));
/// assert_eq!(String::from_utf8(text).unwrap(), "<p>café au lait</p>");
/// ```
pub struct Decoding {
    /// The charset the page's reply named labels an encoding.
    labelled: bool,
    charset: Option<String>,
    /// The page's first bytes, while they do not yet tell how it is read.
    start: Vec<u8>,
    read: Option<Read>,
    /// Told the page has no more bytes.
    ended: bool,
}

impl std::fmt::Debug for Decoding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Decoding")
            .field("labelled", &self.labelled)
            .field("charset", &self.charset)
            .field("start", &self.start)
            .field("ended", &self.ended)
            .finish_non_exhaustive()
    }
}

/// How the page is read, once its first bytes told.
struct Read {
    sniffed: Sniffed,
    /// The decoder of a page in another encoding than UTF-8.
    decoder: Option<Decoder>,
    /// The byte order mark still to be read past.
    bom: usize,
    /// What the decoder last gave.
    text: String,
}

impl Decoding {
    /// The reading of a page whose reply named `charset` (none when it named none).
    pub fn new(charset: Option<&str>) -> Self {
        Self {
            labelled: labelled(charset).is_some(),
            charset: charset.map(str::to_string),
            start: Vec::new(),
            read: None,
            ended: false,
        }
    }

    /// How the page is read, once its first bytes told.
    pub fn sniffed(&self) -> Option<Sniffed> {
        self.read.as_ref().map(|read| read.sniffed)
    }

    /// The page's next bytes: `give` is handed what of the page they make readable, as UTF-8.
    pub fn feed(&mut self, bytes: &[u8], give: &mut dyn FnMut(&[u8])) {
        if self.ended {
            return;
        }
        if let Some(read) = &mut self.read {
            read.give(bytes, false, give);
            return;
        }
        self.start.extend_from_slice(bytes);
        let told = if self.labelled {
            BOM_BYTES
        } else {
            PRESCAN_BYTES
        };
        if self.start.len() >= told {
            self.told(give);
        }
    }

    /// The page has no more bytes: what is held of it is given (once).
    pub fn end(&mut self, give: &mut dyn FnMut(&[u8])) {
        if std::mem::replace(&mut self.ended, true) {
            return;
        }
        if self.read.is_none() {
            self.told(give);
        }
        if let Some(read) = &mut self.read {
            read.give(&[], true, give);
        }
    }

    /// The first bytes held tell how the page is read: they are given.
    fn told(&mut self, give: &mut dyn FnMut(&[u8])) {
        let sniffed = sniff(&self.start, self.charset.as_deref());
        let decoder =
            (!sniffed.is_utf8()).then(|| sniffed.encoding.new_decoder_without_bom_handling());
        let mut read = Read {
            sniffed,
            decoder,
            bom: sniffed.bom(),
            text: String::new(),
        };
        let start = std::mem::take(&mut self.start);
        read.give(&start, false, give);
        self.read = Some(read);
    }
}

impl Read {
    fn give(&mut self, bytes: &[u8], last: bool, give: &mut dyn FnMut(&[u8])) {
        let skipped = self.bom.min(bytes.len());
        self.bom -= skipped;
        let bytes = &bytes[skipped..];
        let Some(decoder) = &mut self.decoder else {
            if !bytes.is_empty() {
                give(bytes);
            }
            return;
        };
        self.text.clear();
        let mut at = 0;
        loop {
            let room = decoder
                .max_utf8_buffer_length(bytes.len() - at)
                .expect("a piece of a page is far smaller than memory");
            self.text.reserve(room);
            let (result, read, _) = decoder.decode_to_string(&bytes[at..], &mut self.text, last);
            at += read;
            if result == CoderResult::InputEmpty {
                break;
            }
        }
        if !self.text.is_empty() {
            give(self.text.as_bytes());
        }
    }
}

#[cfg(test)]
#[path = "../tests/unit/stream.rs"]
mod tests;
