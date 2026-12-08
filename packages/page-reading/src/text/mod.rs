//! Text read from a page as a reader sees it: one white space collapse, and the one walk of the text
//! an element shows ([`visible`]).

pub(crate) mod names;
pub(crate) mod visible;

/// Longest text kept for one piece: anything longer is a description or a whole article.
pub const MAX_TEXT_CHARS: usize = 2_000;

/// `texts` joined as a reader sees them, whole: each run of white space one space, none at the
/// ends, the characters that draw nothing left out.
pub fn collapsed<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    collapsed_bounded(texts, usize::MAX)
}

/// [`collapsed`] of `texts`, at most `limit` characters: an ellipsis at its end when they hold more.
pub fn collapsed_bounded<'a>(texts: impl IntoIterator<Item = &'a str>, limit: usize) -> String {
    let mut written = Written::new(limit, Breaks::Spaces);
    for text in texts {
        written.push(text);
        if written.is_full() {
            break;
        }
    }
    written.finish()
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

/// What a line end written in a text becomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Breaks {
    /// A space: the text is one line.
    Spaces,
    /// A line break: the text is in lines.
    Lines,
}

/// What stands between the text written and the next character, if more comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Pending {
    None,
    Space,
    Line,
}

/// Text written as a reader sees it, of pieces: white space collapsed, a line end a line break or a
/// space ([`Breaks`]), no blank line, nothing at the ends, at most `limit` characters.
#[derive(Debug)]
pub(crate) struct Written {
    out: String,
    pending: Pending,
    breaks: Breaks,
    chars: usize,
    limit: usize,
    truncated: bool,
}

impl Written {
    /// An empty text that keeps at most `limit` characters.
    pub(crate) fn new(limit: usize, breaks: Breaks) -> Self {
        Self {
            out: String::new(),
            pending: Pending::None,
            breaks,
            chars: 0,
            limit,
            truncated: false,
        }
    }

    /// `piece` added, its white space collapsed.
    pub(crate) fn push(&mut self, piece: &str) {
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
            match self.pending {
                Pending::None => {}
                Pending::Space => self.out.push(' '),
                Pending::Line => self.out.push('\n'),
            }
            if self.pending != Pending::None {
                self.chars += 1;
                self.pending = Pending::None;
            }
            self.out.push(ch);
            self.chars += 1;
        }
    }

    /// A word boundary: a space if more text follows.
    pub(crate) fn space(&mut self) {
        self.wait(Pending::Space);
    }

    /// A line end (a block's edge, `<br>`): a line break, or a space in a text of one line, if more
    /// text follows.
    pub(crate) fn line_end(&mut self) {
        self.wait(match self.breaks {
            Breaks::Spaces => Pending::Space,
            Breaks::Lines => Pending::Line,
        });
    }

    fn wait(&mut self, pending: Pending) {
        if !self.out.is_empty() {
            self.pending = self.pending.max(pending);
        }
    }

    /// Whether input went past the limit.
    pub(crate) fn is_full(&self) -> bool {
        self.truncated
    }

    /// The text, an ellipsis at its end when input went past the limit.
    pub(crate) fn finish(mut self) -> String {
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
