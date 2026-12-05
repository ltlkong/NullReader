//! `text`: the visible text of the page, one block per line.

use crate::parsers::markdown::helpers::entities;

/// How an element affects line structure.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Block {
    /// Starts on its own line.
    Line,
    /// Separated from its neighbours by a blank line.
    Paragraph,
}

pub(crate) fn block_kind(tag: &str) -> Option<Block> {
    Some(match tag {
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "ul" | "ol" | "table" | "blockquote"
        | "pre" | "article" | "section" | "main" | "figure" | "dl" | "hr" => Block::Paragraph,
        "div" | "li" | "tr" | "header" | "figcaption" | "dt" | "dd" | "address" | "details"
        | "summary" | "caption" | "thead" | "tbody" | "option" => Block::Line,
        _ => return None,
    })
}

/// Elements whose content is page chrome or not text at all.
pub(crate) fn is_skipped(tag: &str) -> bool {
    matches!(
        tag,
        "nav" | "footer" | "aside" | "svg" | "template" | "select" | "button" | "canvas" | "form"
    )
}

/// Incremental plain-text builder.
#[derive(Default)]
pub(crate) struct TextWriter {
    out: String,
    /// Whether any visible character has been written yet.
    started: bool,
    /// Newlines owed before the next visible character (2 = blank line).
    pending_break: u8,
    /// Separator owed within a line: a collapsed space or a cell tab.
    pending_sep: Option<char>,
    /// Tail of the previous chunk that may be a split character reference.
    carry: String,
}

impl TextWriter {
    pub(crate) fn block(&mut self, kind: Block) {
        let want = if kind == Block::Paragraph { 2 } else { 1 };
        self.pending_break = self.pending_break.max(want);
        self.pending_sep = None;
    }

    /// Cell boundary inside a table row.
    pub(crate) fn cell(&mut self) {
        if self.started && self.pending_break == 0 {
            self.pending_sep = Some('\t');
        }
    }

    pub(crate) fn text(&mut self, raw: &str, last_in_node: bool) {
        let mut chunk = std::mem::take(&mut self.carry);
        chunk.push_str(raw);
        if !last_in_node {
            let tail = entities::incomplete_tail(&chunk);
            self.carry = chunk.split_off(chunk.len() - tail);
        }
        for ch in entities::decode(&chunk).chars() {
            if ch.is_whitespace() {
                if self.started && self.pending_break == 0 && self.pending_sep.is_none() {
                    self.pending_sep = Some(' ');
                }
                continue;
            }
            if self.pending_break > 0 {
                if self.started {
                    for _ in 0..self.pending_break {
                        self.out.push('\n');
                    }
                }
                self.pending_break = 0;
                self.pending_sep = None;
            } else if let Some(sep) = self.pending_sep.take() {
                self.out.push(sep);
            }
            self.out.push(ch);
            self.started = true;
        }
    }

    /// Take what has been produced since the last call.
    pub(crate) fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }

    pub(crate) fn finish(&mut self) -> String {
        if self.started {
            self.out.push('\n');
        }
        self.take()
    }
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/markdown/outputs/text/mod.rs"]
mod tests;
