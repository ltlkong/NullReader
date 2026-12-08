//! What is written: a tree of what Markdown can write, held in one arena, which every reader builds
//! (a page's cleaning, a document's reading, a JSON value's walk) and the one writer writes.

/// A node's place in the arena.
pub(crate) type Id = u32;

/// No node.
pub(crate) const NONE: Id = Id::MAX;

/// The root: the page's body, or its document.
pub(crate) const ROOT: Id = 0;

/// What a node is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind<'a> {
    /// Everything written.
    Root,
    /// A block with no Markdown form of its own: what it holds, its runs of words each a paragraph.
    Block,
    /// A heading, its level as the outline writes it.
    Heading(u8),
    /// A line of bold words: a heading in a list item beside other content, a definition list's
    /// term.
    BoldLine,
    /// A list.
    List { ordered: bool, start: u32 },
    /// A list item.
    Item,
    /// A block quote.
    Quote,
    /// A code block.
    Code {
        code: String,
        language: Option<String>,
    },
    /// A horizontal rule.
    Rule,
    /// A link around blocks with no heading: its words one link, a paragraph of its own.
    LinkLine(String),
    /// A block written as one line: the words of the blocks it holds in it, apart.
    Line,
    /// A GFM table: its cells, its children, where its grid places them.
    Table(Box<Grid>),
    /// What an inline element with no Markdown form holds; around blocks, they stand in its place.
    Span,
    /// Bold.
    Strong,
    /// Italic.
    Emphasis,
    /// A superscript, written as its HTML tag.
    Sup,
    /// A subscript, written as its HTML tag.
    Sub,
    /// Inline HTML tags enclosing content that still goes through the Markdown writer.
    InlineTag {
        opening: String,
        closing: &'static str,
    },
    /// Inline code.
    InlineCode,
    /// A structure with no native Markdown syntax, written as inert inline HTML.
    InlineHtml { markup: String, text: String },
    /// A link to an address.
    Link(String),
    /// An image: its address and its alternative text.
    Image { src: String, alt: String },
    /// Text of the page, as written.
    Text(&'a str),
    /// Words the cleaning writes (a link's name, the controls of a code block).
    Words(String),
    /// A space between two things on a line.
    Space,
    /// A line break.
    Break,
}

impl Kind<'_> {
    /// Whether the node starts a line of its own.
    pub(crate) fn is_block(&self) -> bool {
        matches!(
            self,
            Kind::Root
                | Kind::Block
                | Kind::Heading(_)
                | Kind::BoldLine
                | Kind::List { .. }
                | Kind::Item
                | Kind::Quote
                | Kind::Code { .. }
                | Kind::Rule
                | Kind::LinkLine(_)
                | Kind::Line
                | Kind::Table(_)
        )
    }
}

/// Where a GFM table's cells stand: each the nodes it holds, in order, none for an empty one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Grid {
    /// Its header row: a cell a column.
    pub(crate) header: Vec<Vec<Id>>,
    /// Its rows, each as wide as the header.
    pub(crate) rows: Vec<Vec<Vec<Id>>>,
}

/// What a node holds at any depth.
#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Holds {
    /// Words, or an image.
    pub(crate) words: bool,
    /// A block.
    pub(crate) block: bool,
    /// A heading.
    pub(crate) heading: bool,
    /// A list item of its own (not a nested list's).
    pub(crate) item: bool,
}

/// A node of the cleaned page.
#[derive(Clone, Debug)]
pub(crate) struct Node<'a> {
    pub(crate) kind: Kind<'a>,
    pub(crate) parent: Id,
    pub(crate) first: Id,
    pub(crate) last: Id,
    pub(crate) prev: Id,
    pub(crate) next: Id,
    pub(crate) holds: Holds,
    /// A control a visitor presses or fills (a button, a tab).
    pub(crate) control: bool,
    /// Made of an element that runs within its line.
    pub(crate) in_line: bool,
}

/// The cleaned page.
#[derive(Debug)]
pub(crate) struct Tree<'a> {
    nodes: Vec<Node<'a>>,
}

impl<'a> Tree<'a> {
    /// A tree of its root alone.
    pub(crate) fn new() -> Self {
        let mut tree = Self { nodes: Vec::new() };
        tree.nodes.push(Node {
            kind: Kind::Root,
            parent: NONE,
            first: NONE,
            last: NONE,
            prev: NONE,
            next: NONE,
            holds: Holds::default(),
            control: false,
            in_line: false,
        });
        tree
    }

    pub(crate) fn get(&self, id: Id) -> &Node<'a> {
        &self.nodes[id as usize]
    }

    pub(crate) fn get_mut(&mut self, id: Id) -> &mut Node<'a> {
        &mut self.nodes[id as usize]
    }

    pub(crate) fn kind(&self, id: Id) -> &Kind<'a> {
        &self.get(id).kind
    }

    /// The number of nodes made so far: the id the next one gets.
    pub(crate) fn len(&self) -> Id {
        Id::try_from(self.nodes.len()).expect("fewer nodes than ids")
    }

    /// A new node of `kind`, the last child of `parent`.
    pub(crate) fn append(&mut self, parent: Id, kind: Kind<'a>) -> Id {
        let id = self.len();
        self.nodes.push(Node {
            kind,
            parent: NONE,
            first: NONE,
            last: NONE,
            prev: NONE,
            next: NONE,
            holds: Holds::default(),
            control: false,
            in_line: false,
        });
        self.link_last(parent, id);
        id
    }

    /// Links a node with no parent as the last child of `parent`.
    fn link_last(&mut self, parent: Id, id: Id) {
        let last = self.get(parent).last;
        let node = self.get_mut(id);
        node.parent = parent;
        node.prev = last;
        node.next = NONE;
        if last == NONE {
            self.get_mut(parent).first = id;
        } else {
            self.get_mut(last).next = id;
        }
        self.get_mut(parent).last = id;
    }

    /// Takes a node out of its parent, with what it holds.
    pub(crate) fn unlink(&mut self, id: Id) {
        let Node {
            parent, prev, next, ..
        } = *self.get(id);
        if parent == NONE {
            return;
        }
        if prev == NONE {
            self.get_mut(parent).first = next;
        } else {
            self.get_mut(prev).next = next;
        }
        if next == NONE {
            self.get_mut(parent).last = prev;
        } else {
            self.get_mut(next).prev = prev;
        }
        let node = self.get_mut(id);
        node.parent = NONE;
        node.prev = NONE;
        node.next = NONE;
    }

    /// Removes the last node made, with what it holds.
    pub(crate) fn remove_last_made(&mut self, id: Id) {
        self.unlink(id);
        self.nodes.truncate(id as usize);
    }

    /// Removes what the last node made holds, the node kept.
    pub(crate) fn remove_descendants_of_last_made(&mut self, id: Id) {
        self.nodes.truncate(id as usize + 1);
        let node = self.get_mut(id);
        node.first = NONE;
        node.last = NONE;
    }

    /// The children of a node, in order (a copy: the caller may relink them).
    pub(crate) fn children(&self, id: Id) -> Vec<Id> {
        let mut out = Vec::new();
        let mut child = self.get(id).first;
        while child != NONE {
            out.push(child);
            child = self.get(child).next;
        }
        out
    }

    /// Puts `ids` in place of `at` among its siblings, in order; `at` leaves the tree.
    pub(crate) fn replace_with(&mut self, at: Id, ids: &[Id]) {
        for &id in ids {
            self.unlink(id);
        }
        let Node {
            parent, prev, next, ..
        } = *self.get(at);
        self.unlink(at);
        let mut before = prev;
        for &id in ids {
            let node = self.get_mut(id);
            node.parent = parent;
            node.prev = before;
            if before == NONE {
                self.get_mut(parent).first = id;
            } else {
                self.get_mut(before).next = id;
            }
            before = id;
        }
        if before == NONE {
            self.get_mut(parent).first = next;
        } else {
            self.get_mut(before).next = next;
        }
        if next == NONE {
            self.get_mut(parent).last = before;
        } else {
            self.get_mut(next).prev = before;
        }
    }

    /// Sets the children of a node to `ids`, in order, each taken out of wherever it was.
    pub(crate) fn set_children(&mut self, id: Id, ids: &[Id]) {
        for child in self.children(id) {
            self.unlink(child);
        }
        for &child in ids {
            self.unlink(child);
            self.link_last(id, child);
        }
    }

    /// A new node of `kind` with no parent.
    pub(crate) fn make(&mut self, kind: Kind<'a>) -> Id {
        let id = self.len();
        self.nodes.push(Node {
            kind,
            parent: NONE,
            first: NONE,
            last: NONE,
            prev: NONE,
            next: NONE,
            holds: Holds::default(),
            control: false,
            in_line: false,
        });
        id
    }

    /// Whether a node shows words, or an image.
    pub(crate) fn shows_words(&self, id: Id) -> bool {
        let node = self.get(id);
        node.holds.words || own_holds(&node.kind).words
    }

    /// The words a node starts with, `most` characters or so.
    pub(crate) fn leading_words(&self, id: Id, most: usize) -> String {
        let mut words = String::new();
        let mut left = vec![id];
        while let Some(node) = left.pop() {
            if words.chars().nth(most).is_some() {
                break;
            }
            words.push(' ');
            match &self.get(node).kind {
                Kind::Text(text) => words.push_str(text),
                Kind::Words(text) | Kind::InlineHtml { text, .. } => words.push_str(text),
                _ => {
                    let mut child = self.get(node).last;
                    while child != NONE {
                        left.push(child);
                        child = self.get(child).prev;
                    }
                }
            }
        }
        crate::text::collapsed(&words)
    }

    /// The words a node holds, each node's apart from the next's, white space collapsed.
    pub(crate) fn words_within(&self, id: Id, most: usize) -> Option<String> {
        let mut words = String::new();
        let mut characters = 0;
        let mut space = false;
        let mut left = vec![id];
        while let Some(node) = left.pop() {
            space |= !words.is_empty();
            let text = match &self.get(node).kind {
                Kind::Text(text) => *text,
                Kind::Words(text)
                | Kind::Code { code: text, .. }
                | Kind::InlineHtml { text, .. } => text.as_str(),
                _ => {
                    let mut child = self.get(node).last;
                    while child != NONE {
                        left.push(child);
                        child = self.get(child).prev;
                    }
                    continue;
                }
            };
            for c in text.chars() {
                if crate::text::is_blank(c) {
                    space = !words.is_empty();
                    continue;
                }
                if std::mem::take(&mut space) {
                    words.push(' ');
                    characters += 1;
                }
                words.push(c);
                characters += 1;
                if characters > most {
                    return None;
                }
            }
        }
        Some(words)
    }

    /// What a node holds, read from its children: each must be up to date.
    pub(crate) fn holds_of_children(&self, id: Id) -> Holds {
        let mut holds = Holds::default();
        let mut child = self.get(id).first;
        while child != NONE {
            let node = self.get(child);
            let own = own_holds(&node.kind);
            holds.words |= own.words || node.holds.words;
            holds.block |= node.kind.is_block() || node.holds.block;
            holds.heading |= matches!(node.kind, Kind::Heading(_)) || node.holds.heading;
            holds.item |= matches!(node.kind, Kind::Item)
                || (!matches!(node.kind, Kind::List { .. }) && node.holds.item);
            child = node.next;
        }
        holds
    }

    /// Updates what a node holds from its children.
    pub(crate) fn update_holds(&mut self, id: Id) {
        let own = own_holds(&self.get(id).kind);
        let mut holds = self.holds_of_children(id);
        holds.words |= own.words;
        self.get_mut(id).holds = holds;
    }

    /// What each node under `id`, and `id`, holds, read again from the leaves up.
    pub(crate) fn update_holds_under(&mut self, id: Id) {
        let mut order = Vec::new();
        let mut left = vec![id];
        while let Some(node) = left.pop() {
            order.push(node);
            left.extend(self.children(node));
        }
        for node in order.into_iter().rev() {
            self.update_holds(node);
        }
    }
}

/// What a node is by itself: words for text with words, an image, code with words.
fn own_holds(kind: &Kind<'_>) -> Holds {
    let words = match kind {
        Kind::Text(text) => crate::text::holds_words(text),
        Kind::Words(words) => crate::text::holds_words(words),
        Kind::Image { .. } | Kind::InlineHtml { .. } => true,
        Kind::Code { code, .. } => crate::text::holds_words(code),
        _ => false,
    };
    Holds {
        words,
        ..Holds::default()
    }
}
