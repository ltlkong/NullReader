//! A run of words as Markdown.

use std::ops::Range;

use super::escape::{Class, destination, escaped};
use super::references::{Addresses, Label};
use crate::text::{is_blank, is_collapsible, is_markdown_space, is_punctuation};

/// A run of words written.
pub(crate) struct Words {
    /// The words as Markdown, lines parted by `\n`.
    pub(crate) markdown: String,
    /// What a reader reads of them.
    pub(crate) text: String,
    /// The addresses written by reference, each where its number stands in `markdown`, in order.
    pub(crate) labels: Vec<Label>,
}

/// An element Markdown marks around words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mark {
    Strong,
    Emphasis,
    Sup,
    Sub,
    Link,
}

impl Mark {
    fn index(self) -> usize {
        self as usize
    }

    fn is_star(self) -> bool {
        matches!(self, Mark::Strong | Mark::Emphasis)
    }
}

/// How a run of words is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mode {
    /// A paragraph: its lines parted by hard line breaks.
    Paragraph,
    /// A block written on one line: its line breaks are spaces.
    OneLine,
    /// A heading's words: one line, and no line starts in it.
    Heading,
    /// A GFM table's cell: one line, its line breaks written `<br>`, and no line starts in it.
    Cell,
}

enum Token<'t> {
    /// Words, their white space collapsed; none at their ends.
    Text(Range<usize>),
    Space,
    Break,
    Open(Mark, &'t str),
    Close,
    Image {
        src: &'t str,
        alt: &'t str,
    },
    InlineHtml {
        markup: &'t str,
        text: &'t str,
    },
    /// Inline code, its white space collapsed.
    Code(Range<usize>),
}

/// Words and marks as they come, written by `finish`.
#[derive(Default)]
pub(crate) struct Inline<'t> {
    tokens: Vec<Token<'t>>,
    text: String,
}

impl<'t> Inline<'t> {
    /// Text of the page: white space at its ends a space, each run within it one space (a no-break
    /// space kept).
    pub(crate) fn text(&mut self, text: &str) {
        let inner = text.trim_start_matches(is_blank);
        if inner.len() < text.len() {
            self.space();
        }
        let words = inner.trim_end_matches(is_blank);
        if !words.is_empty() {
            let range = self.collapse(words);
            self.tokens.push(Token::Text(range));
        }
        if words.len() < inner.len() {
            self.space();
        }
    }

    fn collapse(&mut self, words: &str) -> Range<usize> {
        let start = self.text.len();
        let mut spaced = false;
        for c in words.chars() {
            if is_collapsible(c) {
                if !spaced {
                    self.text.push(' ');
                }
                spaced = true;
            } else {
                self.text.push(c);
                spaced = false;
            }
        }
        start..self.text.len()
    }

    pub(crate) fn space(&mut self) {
        if !matches!(self.tokens.last(), Some(Token::Space)) {
            self.tokens.push(Token::Space);
        }
    }

    pub(crate) fn hard_break(&mut self) {
        self.tokens.push(Token::Break);
    }

    /// Opens a mark; a link's address is given with it.
    pub(crate) fn open(&mut self, mark: Mark, href: &'t str) {
        self.tokens.push(Token::Open(mark, href));
    }

    /// Closes the mark opened last.
    pub(crate) fn close(&mut self) {
        self.tokens.push(Token::Close);
    }

    pub(crate) fn image(&mut self, src: &'t str, alt: &'t str) {
        self.tokens.push(Token::Image { src, alt });
    }

    pub(crate) fn inline_html(&mut self, markup: &'t str, text: &'t str) {
        self.tokens.push(Token::InlineHtml { markup, text });
    }

    /// Inline code, its text collapsed as HTML shows it; spaces at its ends go outside it.
    pub(crate) fn code(&mut self, code: &str) {
        let inner = code.trim_start_matches(is_blank);
        if inner.len() < code.len() {
            self.space();
        }
        let words = inner.trim_end_matches(is_blank);
        if !words.is_empty() {
            let range = self.collapse(words);
            self.tokens.push(Token::Code(range));
        }
        if words.len() < inner.len() {
            self.space();
        }
    }

    /// Whether nothing was given since the last `finish`.
    pub(crate) fn is_empty(&self) -> bool {
        self.tokens.is_empty()
    }

    /// The words written; none when they show no words.
    pub(crate) fn finish(
        &mut self,
        mode: Mode,
        addresses: Option<&mut Addresses<'t>>,
    ) -> Option<Words> {
        let mut pieces = self.resolve(mode);
        let written = if pieces.iter().any(Piece::is_content) {
            drop_unread_emphasis(&mut pieces, &self.text);
            Some(self.render(&pieces, mode, addresses))
        } else {
            None
        };
        self.tokens.clear();
        self.text.clear();
        written
    }

    /// The tokens as the pieces written.
    fn resolve(&self, mode: Mode) -> Vec<Piece<'t>> {
        let mut pieces = Vec::with_capacity(self.tokens.len());
        let mut stack: Vec<Opened<'t>> = Vec::new();
        let mut pending: Vec<usize> = Vec::new();
        let mut open = [0usize; 5];
        let mut space = false;
        let mut line_break = false;
        let mut line_has_content = false;
        let mut any_content = false;
        let mut pairs = 0;
        for token in &self.tokens {
            match *token {
                Token::Space => space = true,
                Token::Break => {
                    if !matches!(mode, Mode::Paragraph | Mode::Cell) || open[Mark::Link.index()] > 0
                    {
                        space = true;
                    } else if any_content {
                        line_break = true;
                    }
                }
                Token::Open(mark, href) => {
                    if open[mark.index()] > 0 {
                        // Inside the same mark: written once.
                        stack.push(Opened {
                            mark,
                            href,
                            state: State::Within,
                        });
                        continue;
                    }
                    open[mark.index()] += 1;
                    // Two touching marks of one kind are one.
                    let joined = match pieces.last() {
                        Some(&Piece::Star {
                            strong,
                            open: false,
                            pair,
                        }) if mark.is_star()
                            && strong == (mark == Mark::Strong)
                            && !space
                            && !line_break
                            && pending.is_empty() =>
                        {
                            Some(pair)
                        }
                        _ => None,
                    };
                    if let Some(pair) = joined {
                        pieces.pop();
                        stack.push(Opened {
                            mark,
                            href,
                            state: State::Written(pair),
                        });
                    } else {
                        pending.push(stack.len());
                        stack.push(Opened {
                            mark,
                            href,
                            state: State::Waiting,
                        });
                    }
                }
                Token::Close => {
                    let Some(opened) = stack.pop() else { continue };
                    match opened.state {
                        State::Within => {}
                        State::Waiting => {
                            // A mark around nothing is none.
                            pending.pop();
                            open[opened.mark.index()] -= 1;
                        }
                        State::Written(pair) => {
                            open[opened.mark.index()] -= 1;
                            pieces.push(Piece::closing(opened.mark, pair, opened.href));
                        }
                    }
                }
                Token::Text(_)
                | Token::Image { .. }
                | Token::InlineHtml { .. }
                | Token::Code(_) => {
                    if line_break {
                        pieces.push(Piece::Break);
                        line_break = false;
                        space = false;
                        line_has_content = false;
                    }
                    if space && line_has_content {
                        pieces.push(Piece::Space);
                    }
                    space = false;
                    for &at in &pending {
                        let opened = &mut stack[at];
                        opened.state = State::Written(pairs);
                        pieces.push(Piece::opening(opened.mark, pairs));
                        pairs += 1;
                    }
                    pending.clear();
                    let in_link = open[Mark::Link.index()] > 0;
                    pieces.push(match *token {
                        Token::Text(ref range) => Piece::Text {
                            range: range.clone(),
                            in_link,
                        },
                        Token::Image { src, alt } => Piece::Image { src, alt },
                        Token::InlineHtml { markup, text } => Piece::InlineHtml { markup, text },
                        Token::Code(ref range) => Piece::Code(range.clone()),
                        _ => unreachable!("content"),
                    });
                    line_has_content = true;
                    any_content = true;
                }
            }
        }
        pieces
    }

    /// The pieces as characters, each with its class, then escaped; and what a reader reads of
    /// them.
    fn render(
        &self,
        pieces: &[Piece<'t>],
        mode: Mode,
        mut addresses: Option<&mut Addresses<'t>>,
    ) -> Words {
        let mut chars: Vec<char> = Vec::new();
        let mut classes: Vec<Class> = Vec::new();
        let mut text = String::new();
        let mut named = Vec::new();
        let mut put = |text: &str, class: Class| {
            for c in text.chars() {
                chars.push(c);
                classes.push(class);
            }
        };
        // After a link's words or an image's: its address in place, or the number it is listed by.
        let mut address = |put: &mut dyn FnMut(&str, Class), to: &'t str| {
            if let Some(addresses) = addresses.as_deref_mut() {
                let number = addresses.number(to);
                named.push(number);
                put("][", Class::Syntax);
                put(&number.to_string(), Class::Label);
                put("]", Class::Syntax);
            } else {
                put("](", Class::Syntax);
                put(&destination(to), Class::Verbatim);
                put(")", Class::Syntax);
            }
        };
        for piece in pieces {
            match piece {
                Piece::Text { range, in_link } => {
                    let words = &self.text[range.clone()];
                    text.push_str(words);
                    put(
                        words,
                        if *in_link {
                            Class::LinkText
                        } else {
                            Class::Text
                        },
                    );
                }
                Piece::Space => {
                    text.push(' ');
                    put(" ", Class::Text);
                }
                Piece::Break => {
                    text.push('\n');
                    put(
                        if mode == Mode::Cell { "<br>" } else { "\\\n" },
                        Class::Syntax,
                    );
                }
                Piece::Star { strong, .. } => put(if *strong { "**" } else { "*" }, Class::Star),
                Piece::LinkOpen => put("[", Class::OpenBracket),
                Piece::LinkClose { href } => address(&mut put, href),
                Piece::Tag(tag) => put(tag, Class::Syntax),
                Piece::Image { src, alt, .. } => {
                    text.push_str(alt);
                    put("![", Class::Syntax);
                    put(alt, Class::LinkText);
                    address(&mut put, src);
                }
                Piece::InlineHtml {
                    markup,
                    text: shown,
                } => {
                    text.push_str(shown);
                    put(markup, Class::Syntax);
                }
                Piece::Code(range) => {
                    let code = &self.text[range.clone()];
                    text.push_str(code);
                    let fence = "`".repeat(code_fence_length(code));
                    let pad = if code.starts_with('`') || code.ends_with('`') {
                        " "
                    } else {
                        ""
                    };
                    put(&fence, Class::Tick);
                    put(pad, Class::Verbatim);
                    put(code, Class::Verbatim);
                    put(pad, Class::Verbatim);
                    put(&fence, Class::Tick);
                }
            }
        }
        let by_reference = addresses.is_some();
        let (markdown, places) = escaped(&chars, &classes, mode, by_reference);
        let labels = places
            .into_iter()
            .zip(named)
            .map(|(at, number)| Label { at, number })
            .collect();
        Words {
            markdown,
            text,
            labels,
        }
    }
}

/// Where a mark stands as the tokens are resolved.
#[derive(Clone, Copy)]
enum State {
    /// Inside the same mark: not written.
    Within,
    /// Not written until what it holds comes.
    Waiting,
    /// Written, its pair numbered.
    Written(usize),
}

struct Opened<'t> {
    mark: Mark,
    href: &'t str,
    state: State,
}

/// What is written, in order.
#[derive(Clone, Debug)]
enum Piece<'t> {
    Text {
        range: Range<usize>,
        in_link: bool,
    },
    Space,
    Break,
    Star {
        strong: bool,
        open: bool,
        pair: usize,
    },
    LinkOpen,
    LinkClose {
        href: &'t str,
    },
    Tag(&'static str),
    Image {
        src: &'t str,
        alt: &'t str,
    },
    InlineHtml {
        markup: &'t str,
        text: &'t str,
    },
    Code(Range<usize>),
}

impl<'t> Piece<'t> {
    fn opening(mark: Mark, pair: usize) -> Self {
        match mark {
            Mark::Strong => Piece::Star {
                strong: true,
                open: true,
                pair,
            },
            Mark::Emphasis => Piece::Star {
                strong: false,
                open: true,
                pair,
            },
            Mark::Sup => Piece::Tag("<sup>"),
            Mark::Sub => Piece::Tag("<sub>"),
            Mark::Link => Piece::LinkOpen,
        }
    }

    fn closing(mark: Mark, pair: usize, href: &'t str) -> Self {
        match mark {
            Mark::Strong => Piece::Star {
                strong: true,
                open: false,
                pair,
            },
            Mark::Emphasis => Piece::Star {
                strong: false,
                open: false,
                pair,
            },
            Mark::Sup => Piece::Tag("</sup>"),
            Mark::Sub => Piece::Tag("</sub>"),
            Mark::Link => Piece::LinkClose { href },
        }
    }

    fn is_content(&self) -> bool {
        matches!(
            self,
            Piece::Text { .. } | Piece::Image { .. } | Piece::InlineHtml { .. } | Piece::Code(_)
        )
    }

    /// The characters it is written with at its start and its end.
    fn ends(&self, text: &str) -> (char, char) {
        match self {
            Piece::Text { range, .. } => {
                let words = &text[range.clone()];
                (
                    words.chars().next().unwrap_or(' '),
                    words.chars().next_back().unwrap_or(' '),
                )
            }
            Piece::Space => (' ', ' '),
            Piece::Break => ('\\', '\n'),
            Piece::Star { .. } => ('*', '*'),
            Piece::LinkOpen => ('[', '['),
            Piece::LinkClose { .. } => (']', ')'),
            Piece::Tag(_) | Piece::InlineHtml { .. } => ('<', '>'),
            Piece::Image { .. } => ('!', ')'),
            Piece::Code(_) => ('`', '`'),
        }
    }
}

/// The shortest run of backticks that a code span's text holds no run of.
fn code_fence_length(code: &str) -> usize {
    let mut runs = Vec::new();
    let mut run = 0;
    for c in code.chars().chain(std::iter::once(' ')) {
        if c == '`' {
            run += 1;
        } else if run > 0 {
            runs.push(run);
            run = 0;
        }
    }
    // One of the first `runs.len() + 1` lengths is no run's.
    (1..=runs.len() + 1)
        .find(|length| !runs.contains(length))
        .unwrap_or(1)
}

/// What a run of emphasis marks is to CommonMark.
#[derive(Clone, Copy)]
struct Run {
    left: bool,
    right: bool,
    length: usize,
}

/// Emphasis written without its marks where CommonMark would not read them as marks.
fn drop_unread_emphasis(pieces: &mut Vec<Piece<'_>>, text: &str) {
    loop {
        let mut opened: Vec<Option<Run>> = Vec::new();
        let mut closed: Vec<Option<Run>> = Vec::new();
        let mut unread: Vec<bool> = Vec::new();
        let mut at = 0;
        while at < pieces.len() {
            if !matches!(pieces[at], Piece::Star { .. }) {
                at += 1;
                continue;
            }
            let start = at;
            while at < pieces.len() && matches!(pieces[at], Piece::Star { .. }) {
                at += 1;
            }
            let before = start
                .checked_sub(1)
                .map(|before| pieces[before].ends(text).1);
            let after = pieces.get(at).map(|after| after.ends(text).0);
            let space = |c: Option<char>| c.is_none_or(is_markdown_space);
            let punctuation = |c: Option<char>| c.is_some_and(is_punctuation);
            let left =
                !space(after) && (!punctuation(after) || space(before) || punctuation(before));
            let right =
                !space(before) && (!punctuation(before) || space(after) || punctuation(after));
            let length = pieces[start..at]
                .iter()
                .map(|piece| {
                    if matches!(piece, Piece::Star { strong: true, .. }) {
                        2
                    } else {
                        1
                    }
                })
                .sum();
            let run = Run {
                left,
                right,
                length,
            };
            for piece in &pieces[start..at] {
                let &Piece::Star { open, pair, .. } = piece else {
                    continue;
                };
                let sides = if open { &mut opened } else { &mut closed };
                if sides.len() <= pair {
                    sides.resize(pair + 1, None);
                }
                sides[pair] = Some(run);
                if (open && !left) || (!open && !right) {
                    mark_unread(&mut unread, pair);
                }
            }
        }
        for pair in 0..opened.len().min(closed.len()) {
            if let (Some(first), Some(last)) = (opened[pair], closed[pair]) {
                let either = (first.left && first.right) || (last.left && last.right);
                let sum = first.length + last.length;
                if either && sum % 3 == 0 && !(first.length % 3 == 0 && last.length % 3 == 0) {
                    mark_unread(&mut unread, pair);
                }
            }
        }
        if !unread.contains(&true) {
            return;
        }
        pieces.retain(
            |piece| !matches!(piece, Piece::Star { pair, .. } if unread.get(*pair) == Some(&true)),
        );
    }
}

fn mark_unread(unread: &mut Vec<bool>, pair: usize) {
    if unread.len() <= pair {
        unread.resize(pair + 1, false);
    }
    unread[pair] = true;
}

#[cfg(test)]
#[path = "../../tests/unit/write/inline.rs"]
mod tests;
