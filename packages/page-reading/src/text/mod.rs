//! Text read from a page as a reader sees it.

pub(crate) mod names;
pub(crate) mod visible;

/// Longest text kept for one piece: anything longer is a description or a whole article.
pub const MAX_TEXT_CHARS: usize = 2_000;

/// `texts` joined as a reader sees them, whole.
pub fn collapsed<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let mut buf = TextBuf::new(usize::MAX);
    for text in texts {
        buf.push(text);
    }
    buf.finish()
}

/// How many characters [`collapsed`] makes of `texts`, nothing kept.
pub fn collapsed_len<'a>(texts: impl IntoIterator<Item = &'a str>) -> usize {
    let (mut len, mut space) = (0, false);
    for ch in texts.into_iter().flat_map(str::chars) {
        if is_invisible(ch) {
            continue;
        }
        if ch.is_whitespace() {
            space = len > 0;
        } else {
            len += 1 + usize::from(space);
            space = false;
        }
    }
    len
}

/// Collapsed text built from pieces.
#[derive(Debug)]
pub struct TextBuf {
    out: String,
    pending_space: bool,
    chars: usize,
    limit: usize,
    truncated: bool,
}

impl TextBuf {
    /// An empty text that keeps at most `limit` characters.
    pub fn new(limit: usize) -> Self {
        Self {
            out: String::new(),
            pending_space: false,
            chars: 0,
            limit,
            truncated: false,
        }
    }

    /// `piece` added, its whitespace collapsed.
    pub fn push(&mut self, piece: &str) {
        for ch in piece.chars() {
            if is_invisible(ch) {
                continue;
            }
            if ch.is_whitespace() {
                self.space();
                continue;
            }
            if self.chars >= self.limit {
                self.truncated = true;
                return;
            }
            if self.pending_space {
                self.out.push(' ');
                self.chars += 1;
                self.pending_space = false;
            }
            self.out.push(ch);
            self.chars += 1;
        }
    }

    /// A word boundary (block edge, `<br>`): becomes a space if more text follows.
    pub fn space(&mut self) {
        if !self.out.is_empty() {
            self.pending_space = true;
        }
    }

    /// Whether input went past the limit.
    pub fn is_full(&self) -> bool {
        self.truncated
    }

    /// The text, an ellipsis at its end when input went past the limit.
    pub fn finish(mut self) -> String {
        if self.truncated {
            self.out.push('\u{2026}');
        }
        self.out
    }
}

/// Format characters that render as nothing but would otherwise end up in text.
fn is_invisible(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' | '\u{00AD}'
    )
}

#[cfg(test)]
#[path = "../../tests/unit/text/mod.rs"]
mod tests;
