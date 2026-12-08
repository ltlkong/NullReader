//! A PDF's Markdown, as `anydoc` has `pdf-inspector` write it (a PDF has no form in `anydoc`'s
//! model), read back with `pulldown-cmark` into the tree the one writer writes, in one pass over its
//! events: its text borrowed wherever it reads as written, and nothing written as HTML.
//!
//! What `pdf-inspector` writes: headings, paragraphs, lists, block quotes, fenced code, GFM tables,
//! bold and italic, links, and its own inline tags, `<sup>`, `<sub>`, `<u>` and `<s>`, around the
//! runs the PDF draws raised, lowered, underlined or struck through. It escapes nothing: inline HTML
//! that is none of its tags is the PDF's own text, written as such.

#[cfg(test)]
#[path = "../../tests/unit/document/pdf.rs"]
mod tests;

use pulldown_cmark::{CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};
use url::Url;

use crate::address::{link_address, written_form};
use crate::caller::{Stop, Stopped};
use crate::tree::{Grid, Id, Kind, ROOT, Tree};

/// The extensions of CommonMark `pdf-inspector` writes: tables alone (it writes struck text as
/// `<s>`, so a `~` is the PDF's own).
const READ_WITH: Options = Options::ENABLE_TABLES;

/// The tree of `markdown`, a PDF's, at `url`.
pub(super) fn tree<'m>(
    markdown: &'m str,
    url: Option<&Url>,
    stop: &Stop<'_>,
) -> Result<Tree<'m>, Stopped> {
    let mut read = Read {
        tree: Tree::new(),
        url,
        open: vec![Open {
            id: ROOT,
            tag: None,
        }],
        tables: Vec::new(),
        code: None,
        html: None,
    };
    for event in Parser::new_ext(markdown, READ_WITH) {
        stop.step()?;
        read.event(event);
    }
    let mut tree = read.tree;
    tree.update_holds_under(ROOT);
    Ok(tree)
}

/// The inline tags `pdf-inspector` writes, each with what it is in the tree: a raised run, a lowered
/// one, and an underlined and a struck one, which a page's `<u>` and `<s>` are too (their words).
const TAGS: [(&str, Kind<'static>); 4] = [
    ("sup", Kind::Sup),
    ("sub", Kind::Sub),
    ("u", Kind::Span),
    ("s", Kind::Span),
];

/// A node open for what comes: one a CommonMark tag made, or one an inline tag opened, by its name.
struct Open {
    id: Id,
    tag: Option<&'static str>,
}

/// A table being read: its node, and the cells of its header and rows as they come.
struct Table {
    node: Id,
    in_head: bool,
    header: Vec<Vec<Id>>,
    row: Vec<Vec<Id>>,
    rows: Vec<Vec<Vec<Id>>>,
}

/// The tree being read.
struct Read<'m, 'u> {
    tree: Tree<'m>,
    /// What the PDF's relative addresses are resolved against; none for a PDF with no address,
    /// whose relative addresses are written as they stand.
    url: Option<&'u Url>,
    /// The nodes open, the innermost last.
    open: Vec<Open>,
    /// The tables open, the innermost last.
    tables: Vec<Table>,
    /// A code block's text and language, while it is read.
    code: Option<(String, Option<String>)>,
    /// An HTML block's text, while it is read.
    html: Option<String>,
}

impl<'m> Read<'m, '_> {
    fn current(&self) -> Id {
        self.open.last().map_or(ROOT, |open| open.id)
    }

    fn event(&mut self, event: Event<'m>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => match &mut self.code {
                Some((code, _)) => code.push_str(&text),
                None => self.text(self.current(), text),
            },
            Event::Code(code) => {
                let at = self.tree.append(self.current(), Kind::InlineCode);
                self.text(at, code);
            }
            Event::Html(html) => {
                if let Some(block) = &mut self.html {
                    block.push_str(&html);
                }
            }
            Event::InlineHtml(html) => self.inline_html(html),
            Event::SoftBreak => {
                self.tree.append(self.current(), Kind::Space);
            }
            Event::HardBreak => {
                self.tree.append(self.current(), Kind::Break);
            }
            Event::Rule => {
                self.tree.append(self.current(), Kind::Rule);
            }
            // Never read: `READ_WITH` enables none of them.
            Event::FootnoteReference(_)
            | Event::TaskListMarker(_)
            | Event::InlineMath(_)
            | Event::DisplayMath(_) => {}
        }
    }

    /// Text: borrowed from the Markdown where it is written there as it reads (no escape or entity
    /// in it), else its own.
    fn text(&mut self, parent: Id, text: CowStr<'m>) {
        let kind = match text {
            CowStr::Borrowed(text) => Kind::Text(text),
            text => Kind::Words(text.into_string()),
        };
        self.tree.append(parent, kind);
    }

    fn start(&mut self, tag: Tag<'m>) {
        let kind = match tag {
            Tag::Paragraph => Kind::Block,
            Tag::Heading { level, .. } => Kind::Heading(level as u8),
            Tag::BlockQuote(_) => Kind::Quote,
            Tag::CodeBlock(kind) => {
                let language = match kind {
                    CodeBlockKind::Fenced(info) => {
                        info.split_whitespace().next().map(str::to_owned)
                    }
                    CodeBlockKind::Indented => None,
                };
                self.code = Some((String::new(), language));
                return;
            }
            Tag::HtmlBlock => {
                self.html = Some(String::new());
                return;
            }
            Tag::List(start) => Kind::List {
                ordered: start.is_some(),
                start: start.map_or(1, |start| u32::try_from(start).unwrap_or(u32::MAX)),
            },
            Tag::Item => Kind::Item,
            Tag::Table(_) => {
                let node = self
                    .tree
                    .append(self.current(), Kind::Table(Box::default()));
                self.tables.push(Table {
                    node,
                    in_head: false,
                    header: Vec::new(),
                    row: Vec::new(),
                    rows: Vec::new(),
                });
                self.open.push(Open {
                    id: node,
                    tag: None,
                });
                return;
            }
            Tag::TableHead => {
                if let Some(table) = self.tables.last_mut() {
                    table.in_head = true;
                }
                return;
            }
            Tag::TableRow => return,
            // A cell is a holder of its own under its table, which its grid places.
            Tag::TableCell => Kind::Block,
            Tag::Emphasis => Kind::Emphasis,
            Tag::Strong => Kind::Strong,
            Tag::Link { dest_url, .. } => match written_form(&dest_url, self.url, link_address) {
                Some(address) => Kind::Link(address),
                None => Kind::Span,
            },
            // A PDF's image is in its file, so `pdf-inspector` names no address for one: it is what
            // its alternative text says, as an image with no address is in every document.
            Tag::Image { .. } => Kind::Span,
            // Never read: `READ_WITH` enables none of them.
            Tag::FootnoteDefinition(_)
            | Tag::DefinitionList
            | Tag::DefinitionListTitle
            | Tag::DefinitionListDefinition
            | Tag::Strikethrough
            | Tag::Superscript
            | Tag::Subscript
            | Tag::MetadataBlock(_) => Kind::Span,
        };
        let id = self.tree.append(self.current(), kind);
        self.open.push(Open { id, tag: None });
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::CodeBlock => {
                if let Some((code, language)) = self.code.take() {
                    let code = code.trim_end_matches(['\n', '\r']).to_owned();
                    self.tree
                        .append(self.current(), Kind::Code { code, language });
                }
            }
            TagEnd::HtmlBlock => {
                if let Some(html) = self.html.take() {
                    self.html_block(html);
                }
            }
            TagEnd::TableHead => {
                if let Some(table) = self.tables.last_mut() {
                    table.in_head = false;
                }
            }
            TagEnd::TableRow => {
                if let Some(table) = self.tables.last_mut() {
                    let row = std::mem::take(&mut table.row);
                    table.rows.push(row);
                }
            }
            TagEnd::TableCell => {
                let cell = self.close();
                if let Some(table) = self.tables.last_mut() {
                    if table.in_head {
                        table.header.push(vec![cell]);
                    } else {
                        table.row.push(vec![cell]);
                    }
                }
            }
            TagEnd::Table => {
                self.close();
                if let Some(Table {
                    node,
                    header,
                    mut rows,
                    ..
                }) = self.tables.pop()
                {
                    for row in &mut rows {
                        row.resize(header.len(), Vec::new());
                    }
                    self.tree.get_mut(node).kind = Kind::Table(Box::new(Grid { header, rows }));
                }
            }
            _ => {
                self.close();
            }
        }
    }

    /// Closes the innermost node a CommonMark tag made, with the inline tags still open in it, and
    /// gives its id.
    fn close(&mut self) -> Id {
        while let Some(open) = self.open.pop() {
            if open.tag.is_none() {
                return open.id;
            }
        }
        ROOT
    }

    /// An inline tag of `pdf-inspector`'s opens a node or closes the one it opened, in the node a
    /// CommonMark tag made that holds it (a closing tag with none open there closes nothing); any
    /// other inline HTML is the PDF's own text.
    fn inline_html(&mut self, html: CowStr<'m>) {
        let markup = html.trim();
        let name = markup
            .strip_prefix('<')
            .and_then(|markup| markup.strip_suffix('>'))
            .unwrap_or_default();
        let (closing, name) = match name.strip_prefix('/') {
            Some(name) => (true, name),
            None => (false, name),
        };
        let Some((name, kind)) = TAGS.iter().find(|(tag, _)| tag.eq_ignore_ascii_case(name)) else {
            self.text(self.current(), html);
            return;
        };
        if !closing {
            let id = self.tree.append(self.current(), kind.clone());
            self.open.push(Open {
                id,
                tag: Some(name),
            });
            return;
        }
        let at = self
            .open
            .iter()
            .rposition(|open| open.tag.is_none() || open.tag == Some(name));
        if let Some(at) = at
            && self.open[at].tag.is_some()
        {
            self.open.truncate(at);
        }
    }

    /// An HTML block: a comment alone is `pdf-inspector`'s mark of where a page begins, which shows
    /// nothing; any other is the PDF's own text, a paragraph of its words.
    fn html_block(&mut self, html: String) {
        let markup = html.trim();
        if markup.starts_with("<!--") && markup.ends_with("-->") {
            return;
        }
        let paragraph = self.tree.append(self.current(), Kind::Block);
        self.tree.append(paragraph, Kind::Words(html));
    }
}
