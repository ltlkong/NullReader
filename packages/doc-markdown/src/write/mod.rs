//! Writing: the cleaned page as CommonMark, straight from its tree.

mod escape;
mod frame_lines;
mod glance;
mod inline;
mod references;
mod table;
mod yaml;

use std::ops::Range;

use url::Url;

use crate::caller::{Stop, Stopped};
use crate::tree::{Id, Kind, NONE, ROOT, Tree};
use crate::{Links, Writing};
use glance::{Counted, words_of};
use inline::{Inline, Mark, Mode, Words};
use references::{Addresses, Label};

pub(crate) use frame_lines::within_frame_lines;
pub(crate) use glance::About;

/// The tree written: its addresses in place, or by reference, as `writing` says, what the glance
/// counts counted when it asks for one.
pub(crate) fn write<'t>(
    tree: &'t Tree<'_>,
    writing: &Writing<'_>,
    stop: &Stop<'_>,
) -> Result<Written<'t>, Stopped> {
    let mut writer = Writer {
        addresses: (writing.links == Links::Reference).then(Addresses::default),
        counted: writing.glance.then(Vec::new),
        ..Writer::default()
    };
    let mut left: Vec<(Id, bool)> = vec![(ROOT, false)];
    while let Some((id, leaving)) = left.pop() {
        stop.step()?;
        if leaving {
            writer.leave(tree, id);
        } else {
            writer.enter(tree, id, &mut left);
        }
    }
    writer.paragraph();
    let end = writer.out.trim_end().len();
    writer.out.truncate(end);
    Ok(Written {
        markdown: writer.out,
        labels: writer.labels,
        addresses: writer.addresses.unwrap_or_default(),
        counted: writer.counted.unwrap_or_default(),
    })
}

/// The tree of a document at `url` (none for one that has no address) that says nothing of itself
/// (a document's file, a JSON value) written whole, as `writing` says.
pub(crate) fn whole(
    tree: &Tree<'_>,
    url: Option<&Url>,
    writing: &Writing<'_>,
    stop: &Stop<'_>,
) -> Result<String, Stopped> {
    let written = write(tree, writing, stop)?;
    let kept = 0..written.markdown.len();
    let about = About::default();
    Ok(written.finish(kept, writing.glance.then_some((&about, url))))
}

/// The tree written, to be finished.
pub(crate) struct Written<'t> {
    /// The Markdown, its addresses' numbers those first met.
    pub(crate) markdown: String,
    /// Where each address written by reference stands, in order.
    labels: Vec<Label>,
    addresses: Addresses<'t>,
    /// What the glance counts of each block, in order.
    counted: Vec<Counted>,
}

impl Written<'_> {
    /// `kept` of the Markdown, its addresses listed at its end when they are written by reference,
    /// and the glance before it when `glance` gives what the document says of itself and its
    /// address (none for one that has no address).
    pub(crate) fn finish(
        self,
        kept: Range<usize>,
        glance: Option<(&About<'_>, Option<&Url>)>,
    ) -> String {
        let (markdown, links) = if self.labels.is_empty() {
            let mut markdown = self.markdown;
            markdown.truncate(kept.end);
            markdown.drain(..kept.start);
            (markdown, 0)
        } else {
            references::listed(&self.markdown, kept.clone(), &self.labels, &self.addresses)
        };
        match glance {
            Some((about, url)) => {
                glance::with_glance(markdown, about, url, &self.counted, kept, links)
            }
            None => markdown,
        }
    }
}

/// A block lines are written in.
struct Container {
    /// A quote's `> `; else a list item's marker, then as many spaces.
    marker: Option<String>,
    marker_written: bool,
    /// Whether a line was written in it.
    written: bool,
}

/// A list being written.
struct List {
    ordered: bool,
    delimiter: char,
    next: u64,
    items: usize,
}

/// What separates the next line from the last one written.
#[derive(Clone, Copy)]
struct Gap {
    blank: bool,
    /// How many containers the blank line is in.
    depth: usize,
}

/// The last block written at a depth: a list, of its kind and delimiter, or another block.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Last {
    depth: usize,
    list: Option<(bool, char)>,
}

#[derive(Default)]
struct Writer<'t> {
    out: String,
    containers: Vec<Container>,
    lists: Vec<List>,
    gap: Option<Gap>,
    last: Option<Last>,
    words: Inline<'t>,
    /// The addresses named, when they are written by reference.
    addresses: Option<Addresses<'t>>,
    labels: Vec<Label>,
    /// What the glance counts of each block, when it is asked.
    counted: Option<Vec<Counted>>,
}

impl<'t> Writer<'t> {
    fn enter(&mut self, tree: &'t Tree<'_>, id: Id, left: &mut Vec<(Id, bool)>) {
        let node = tree.get(id);
        let walk_children = |left: &mut Vec<(Id, bool)>| {
            left.push((id, true));
            let mut child = node.last;
            while child != NONE {
                left.push((child, false));
                child = tree.get(child).prev;
            }
        };
        match &node.kind {
            Kind::Root | Kind::Block => {
                self.paragraph();
                walk_children(left);
            }
            Kind::Item if !matches!(tree.kind(node.parent), Kind::List { .. }) => {
                self.paragraph();
                walk_children(left);
            }
            Kind::Span if node.holds.block => {
                let mut child = node.last;
                while child != NONE {
                    left.push((child, false));
                    child = tree.get(child).prev;
                }
            }
            Kind::Heading(level) => {
                self.paragraph();
                add_flat(&mut self.words, tree, id);
                if let Some(written) = self.finish_words(Mode::Heading) {
                    let marks = "#".repeat(usize::from(*level));
                    self.block(&format!("{marks} "), written, Some(*level));
                }
            }
            Kind::BoldLine => {
                self.paragraph();
                self.words.open(Mark::Strong, "");
                add_flat(&mut self.words, tree, id);
                self.words.close();
                if let Some(written) = self.finish_words(Mode::OneLine) {
                    self.block("", written, None);
                }
            }
            Kind::LinkLine(href) => {
                self.paragraph();
                self.words.open(Mark::Link, href);
                add_flat(&mut self.words, tree, id);
                self.words.close();
                if let Some(written) = self.finish_words(Mode::OneLine) {
                    self.block("", written, None);
                }
            }
            Kind::Line => {
                self.paragraph();
                add_flat(&mut self.words, tree, id);
                if let Some(written) = self.finish_words(Mode::OneLine) {
                    self.block("", written, None);
                }
            }
            Kind::Table(grid) => {
                self.paragraph();
                self.table(tree, grid);
            }
            Kind::Code { code, language } => {
                self.paragraph();
                self.code(code, language.as_deref());
            }
            Kind::Rule => {
                self.paragraph();
                self.request_gap(true);
                self.line("", "---");
                self.end_block();
            }
            Kind::List { ordered, start } => {
                self.paragraph();
                self.begin_list(*ordered, *start);
                walk_children(left);
            }
            Kind::Item => {
                self.paragraph();
                self.begin_item();
                walk_children(left);
            }
            Kind::Quote => {
                self.paragraph();
                self.request_gap(true);
                self.containers.push(Container {
                    marker: None,
                    marker_written: false,
                    written: false,
                });
                walk_children(left);
            }
            _ => add_inline(&mut self.words, tree, id),
        }
    }

    fn leave(&mut self, tree: &Tree<'_>, id: Id) {
        self.paragraph();
        match tree.kind(id) {
            Kind::List { .. } => {
                let list = self.lists.pop().expect("a list begun");
                self.last = Some(Last {
                    depth: self.containers.len(),
                    list: Some((list.ordered, list.delimiter)),
                });
            }
            Kind::Item if matches!(tree.kind(tree.get(id).parent), Kind::List { .. }) => {
                self.containers.pop();
            }
            Kind::Quote => {
                self.containers.pop();
                self.last = Some(Last {
                    depth: self.containers.len(),
                    list: None,
                });
            }
            _ => {}
        }
    }

    /// The words gathered so far written as a paragraph, if they show any.
    fn paragraph(&mut self) {
        if self.words.is_empty() {
            return;
        }
        if let Some(written) = self.finish_words(Mode::Paragraph) {
            self.block("", written, None);
        }
    }

    /// The words gathered so far, written as `mode` says.
    fn finish_words(&mut self, mode: Mode) -> Option<Words> {
        self.words.finish(mode, self.addresses.as_mut())
    }

    /// Words written as a block, a blank line before it, `lead` before its first line (a heading's
    /// marks).
    fn block(&mut self, lead: &str, written: Words, level: Option<u8>) {
        self.request_gap(true);
        let mut labels = written.labels.iter().peekable();
        let mut start = 0;
        let mut first = None;
        for line in written.markdown.split('\n') {
            let lead = if first.is_none() { lead } else { "" };
            let at = self.line(lead, line);
            first.get_or_insert(at);
            let end = start + line.len();
            while let Some(label) = labels.next_if(|label| label.at < end) {
                self.labels.push(Label {
                    at: at + lead.len() + label.at - start,
                    number: label.number,
                });
            }
            start = end + 1;
        }
        let outside = self.containers.is_empty();
        if let (Some(counted), Some(at)) = (&mut self.counted, first) {
            let title = written.text.trim();
            counted.push(Counted {
                at,
                words: words_of(&written.text),
                heading: level
                    .filter(|&level| level <= 2 && outside && !title.is_empty())
                    .map(|level| (level, title.to_owned())),
            });
        }
        self.end_block();
    }

    fn code(&mut self, code: &str, language: Option<&str>) {
        if !crate::text::holds_words(code) {
            return;
        }
        let longest = code.split(|c| c != '`').map(str::len).max().unwrap_or(0);
        let fence = "`".repeat(longest.max(2) + 1);
        self.request_gap(true);
        let at = self.line(&fence, language.unwrap_or(""));
        for line in code.split('\n') {
            self.line("", if line.trim().is_empty() { "" } else { line });
        }
        self.line("", &fence);
        if let Some(counted) = &mut self.counted {
            counted.push(Counted {
                at,
                words: words_of(code),
                heading: None,
            });
        }
        self.end_block();
    }

    /// A block ended: the last written at its depth.
    fn end_block(&mut self) {
        self.last = Some(Last {
            depth: self.containers.len(),
            list: None,
        });
    }

    /// A list begun: parted from what is before it by a blank line, or by a line break where it
    /// follows its item's first words and may interrupt them.
    fn begin_list(&mut self, ordered: bool, start: u32) {
        let depth = self.containers.len();
        let in_item = self
            .containers
            .last()
            .is_some_and(|container| container.marker.is_some());
        let after_words = self.last == Some(Last { depth, list: None });
        let interrupts = !ordered || start == 1;
        self.request_gap(!(in_item && after_words && interrupts));
        let (usual, other) = if ordered { ('.', ')') } else { ('-', '*') };
        let delimiter = match self.last {
            Some(Last {
                depth: at,
                list: Some((kind, used)),
            }) if at == depth && kind == ordered && used == usual => other,
            _ => usual,
        };
        self.lists.push(List {
            ordered,
            delimiter,
            next: u64::from(start),
            items: 0,
        });
    }

    /// A list item begun: after the list's first, parted from the one before by a line break.
    fn begin_item(&mut self) {
        let list = self.lists.last_mut().expect("a list begun");
        let marker = if list.ordered {
            let marker = format!("{}{} ", list.next, list.delimiter);
            list.next += 1;
            marker
        } else {
            format!("{} ", list.delimiter)
        };
        list.items += 1;
        if list.items > 1 {
            self.request_gap(false);
        }
        self.containers.push(Container {
            marker: Some(marker),
            marker_written: false,
            written: false,
        });
    }

    /// What parts the next line from the last: a blank line or a line break.
    fn request_gap(&mut self, blank: bool) {
        let depth = self.containers.len();
        let written = self
            .containers
            .last()
            .map_or(!self.out.is_empty(), |container| container.written);
        if !written {
            return;
        }
        self.gap = Some(match self.gap {
            Some(gap) => Gap {
                blank: gap.blank || blank,
                depth: gap.depth.min(depth),
            },
            None => Gap { blank, depth },
        });
    }

    /// A line, `lead` then `content`, after the gap before it, its containers' marks before it.
    fn line(&mut self, lead: &str, content: &str) -> usize {
        if let Some(gap) = self.gap.take()
            && gap.blank
        {
            self.prefixes(gap.depth);
            self.end_line();
        }
        self.prefixes(self.containers.len());
        let at = self.out.len();
        self.out.push_str(lead);
        self.out.push_str(content);
        self.end_line();
        for container in &mut self.containers {
            container.written = true;
        }
        at
    }

    fn prefixes(&mut self, depth: usize) {
        for container in &mut self.containers[..depth] {
            match &container.marker {
                None => self.out.push_str("> "),
                Some(marker) if !container.marker_written => {
                    self.out.push_str(marker);
                    container.marker_written = true;
                }
                Some(marker) => self.out.extend(std::iter::repeat_n(' ', marker.len())),
            }
        }
    }

    /// Ends a line, no white space left at its end.
    fn end_line(&mut self) {
        let end = self.out.trim_end_matches([' ', '\t']).len();
        self.out.truncate(end);
        self.out.push('\n');
    }
}

/// How the blocks a node holds are written among its words.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Blocks {
    /// Not looked for: what is added runs in its line.
    Inline,
    /// Each apart from what is beside it, in one line.
    Apart,
    /// Each a line of its own, parted from the next by a line break (a table's cell).
    Lines,
}

/// A node's words in a run of words: marks, links, images, code and text.
fn add_inline<'t>(words: &mut Inline<'t>, tree: &'t Tree<'_>, id: Id) {
    add(words, tree, id, Blocks::Inline);
}

/// What a node holds as one line of words: its blocks' words in it, apart.
fn add_flat<'t>(words: &mut Inline<'t>, tree: &'t Tree<'_>, id: Id) {
    let mut child = tree.get(id).last;
    let mut children = Vec::new();
    while child != NONE {
        children.push(child);
        child = tree.get(child).prev;
    }
    for child in children.into_iter().rev() {
        add(words, tree, child, Blocks::Apart);
    }
}

/// A node as lines of words, each block a line of its own.
fn add_lines<'t>(words: &mut Inline<'t>, tree: &'t Tree<'_>, id: Id) {
    add(words, tree, id, Blocks::Lines);
}

fn add<'t>(words: &mut Inline<'t>, tree: &'t Tree<'_>, id: Id, blocks: Blocks) {
    let apart = |words: &mut Inline<'t>, blocks: Blocks| {
        if blocks == Blocks::Lines {
            words.hard_break();
        } else {
            words.space();
        }
    };
    let mut left: Vec<(Id, bool, Blocks)> = vec![(id, false, blocks)];
    while let Some((id, leaving, blocks)) = left.pop() {
        let node = tree.get(id);
        let mark = match &node.kind {
            Kind::Strong => Some((Mark::Strong, "")),
            Kind::Emphasis => Some((Mark::Emphasis, "")),
            Kind::Sup => Some((Mark::Sup, "")),
            Kind::Sub => Some((Mark::Sub, "")),
            Kind::Link(href) | Kind::LinkLine(href) => Some((Mark::Link, href.as_str())),
            _ => None,
        };
        if leaving {
            if mark.is_some() {
                words.close();
            } else if let Kind::InlineTag { closing, .. } = &node.kind {
                words.inline_html(closing, "");
            } else {
                apart(words, blocks);
            }
            continue;
        }
        match &node.kind {
            Kind::Text(text) => words.text(text),
            Kind::Words(text) => words.text(text),
            Kind::Space => words.space(),
            Kind::Break => words.hard_break(),
            Kind::Image { src, alt } => words.image(src, alt),
            Kind::InlineHtml { markup, text } => words.inline_html(markup, text),
            Kind::InlineCode => words.code(&code_text(tree, id)),
            Kind::Code { code, .. } => {
                apart(words, blocks);
                words.text(code);
                apart(words, blocks);
            }
            Kind::Rule => apart(words, blocks),
            kind => {
                if let Some((mark, href)) = mark {
                    words.open(mark, href);
                    left.push((id, true, blocks));
                } else if let Kind::InlineTag { opening, .. } = kind {
                    words.inline_html(opening, "");
                    left.push((id, true, blocks));
                } else if kind.is_block() && blocks != Blocks::Inline {
                    apart(words, blocks);
                    left.push((id, true, blocks));
                }
                let inner = if matches!(kind, Kind::Line) {
                    Blocks::Apart
                } else {
                    blocks
                };
                let mut child = node.last;
                while child != NONE {
                    left.push((child, false, inner));
                    child = tree.get(child).prev;
                }
            }
        }
    }
}

/// The text inline code shows: what it holds, as text, an image its alternative text.
fn code_text(tree: &Tree<'_>, id: Id) -> String {
    let mut text = String::new();
    let mut left = vec![id];
    while let Some(id) = left.pop() {
        match &tree.get(id).kind {
            Kind::Text(words) => text.push_str(words),
            Kind::Words(words) | Kind::InlineHtml { text: words, .. } => text.push_str(words),
            Kind::Space | Kind::Break => text.push(' '),
            Kind::Code { code, .. } => text.push_str(code),
            // Code holds no image: one is its alternative text.
            Kind::Image { alt, .. } => text.push_str(alt),
            _ => {
                let mut child = tree.get(id).last;
                while child != NONE {
                    left.push(child);
                    child = tree.get(child).prev;
                }
            }
        }
    }
    text
}

#[cfg(test)]
#[path = "../../tests/unit/write/mod.rs"]
mod tests;
