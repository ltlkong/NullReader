//! The page as the selectors and the likeness read it.

mod xpath;

use scraper::{ElementRef, Html, Node};

pub(crate) use self::xpath::evaluate;

/// No node: the end of a list of siblings, a parent of the document.
const NONE: u32 = u32::MAX;

/// What a node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Document,
    Element,
    Text,
    Comment,
    Doctype,
    Instruction,
}

/// What a selector finds: nodes, in document order, or the string, number or true/false an XPath
/// gives, written as text.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Found {
    Nodes(Vec<Item>),
    Value(String),
}

/// A node a selector found: a node of the page, or an element's attribute, by its owner and its
/// place among the owner's attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Item {
    Node(u32),
    Attribute { owner: u32, index: u32 },
}

/// The nodes' tables, by a node's place in document order.
#[derive(Debug, Default)]
pub(crate) struct Tables<'h> {
    kind: Vec<Kind>,
    parent: Vec<u32>,
    first: Vec<u32>,
    next: Vec<u32>,
    prev: Vec<u32>,
    /// One past the node's last descendant.
    end: Vec<u32>,
    /// An element's name, a text's, comment's or instruction's data.
    text: Vec<&'h str>,
    /// An instruction's target.
    target: Vec<&'h str>,
    /// Where an element's attributes start in `attributes`, and how many.
    attrs: Vec<(u32, u32)>,
    attributes: Vec<(&'h str, &'h str)>,
}

/// A parsed page, read in document order.
pub(crate) struct NodeTable<'h> {
    tables: Tables<'h>,
    /// Each element's handle, by its place.
    elements: Vec<Option<ElementRef<'h>>>,
}

impl std::fmt::Debug for NodeTable<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NodeTable")
            .field("nodes", &self.tables.kind.len())
            .finish_non_exhaustive()
    }
}

impl<'h> NodeTable<'h> {
    /// The page `html` parsed, read once into document order.
    pub(crate) fn of(html: &'h Html) -> Self {
        enum Step<N> {
            Open(N, u32),
            Close(u32),
        }

        let mut dom = NodeTable {
            tables: Tables::default(),
            elements: Vec::new(),
        };
        let mut last_child: Vec<u32> = Vec::new();
        let mut stack = vec![Step::Open(html.tree.root(), NONE)];
        while let Some(step) = stack.pop() {
            let (node, parent) = match step {
                Step::Close(id) => {
                    dom.tables.end[id as usize] = dom.tables.kind.len() as u32;
                    continue;
                }
                Step::Open(node, parent) => (node, parent),
            };
            let (kind, text, target, element): (Kind, &'h str, &'h str, Option<_>) =
                match node.value() {
                    // A template's content: apart, as the DOM keeps it.
                    Node::Fragment => continue,
                    Node::Document => (Kind::Document, "", "", None),
                    Node::Doctype(_) => (Kind::Doctype, "", "", None),
                    Node::Comment(comment) => (Kind::Comment, &**comment, "", None),
                    Node::Text(text) => (Kind::Text, &**text, "", None),
                    Node::ProcessingInstruction(instruction) => (
                        Kind::Instruction,
                        &*instruction.data,
                        &*instruction.target,
                        None,
                    ),
                    Node::Element(element) => {
                        (Kind::Element, element.name(), "", Some(element.attrs()))
                    }
                };
            let id = dom.tables.kind.len() as u32;
            let t = &mut dom.tables;
            let mut prev = NONE;
            if parent != NONE {
                prev = std::mem::replace(&mut last_child[parent as usize], id);
                if prev == NONE {
                    t.first[parent as usize] = id;
                } else {
                    t.next[prev as usize] = id;
                }
            }
            t.kind.push(kind);
            t.parent.push(parent);
            t.first.push(NONE);
            t.next.push(NONE);
            t.prev.push(prev);
            t.end.push(id + 1);
            t.text.push(text);
            t.target.push(target);
            let at = t.attributes.len() as u32;
            if let Some(attrs) = element {
                t.attributes.extend(attrs);
            }
            t.attrs.push((at, t.attributes.len() as u32 - at));
            last_child.push(NONE);
            dom.elements.push(ElementRef::wrap(node));
            stack.push(Step::Close(id));
            let mut child = node.last_child();
            while let Some(c) = child {
                stack.push(Step::Open(c, id));
                child = c.prev_sibling();
            }
        }
        dom
    }

    /// The nodes' tables, as XPath reads them.
    pub(crate) fn tables(&self) -> &Tables<'h> {
        &self.tables
    }

    /// What node `n` is.
    pub(crate) fn kind(&self, n: u32) -> Kind {
        self.tables.kind[n as usize]
    }

    /// Whether node `n` is an element.
    pub(crate) fn is_element(&self, n: u32) -> bool {
        self.kind(n) == Kind::Element
    }

    /// Element `n`'s handle.
    pub(crate) fn element(&self, n: u32) -> Option<ElementRef<'h>> {
        self.elements[n as usize]
    }

    /// Every element, in document order.
    pub(crate) fn elements(&self) -> impl Iterator<Item = u32> + '_ {
        (0..self.tables.kind.len() as u32).filter(|&n| self.is_element(n))
    }

    /// Element `n`'s name as the parse gives it (lower case in HTML).
    pub(crate) fn name(&self, n: u32) -> &'h str {
        self.tables.text[n as usize]
    }

    /// A text's, comment's or instruction's data; nothing for any other node.
    pub(crate) fn data(&self, n: u32) -> &'h str {
        match self.kind(n) {
            Kind::Text | Kind::Comment | Kind::Instruction => self.tables.text[n as usize],
            _ => "",
        }
    }

    /// Element `n`'s attributes, by name and value.
    pub(crate) fn attributes(&self, n: u32) -> &[(&'h str, &'h str)] {
        let (at, count) = self.tables.attrs[n as usize];
        &self.tables.attributes[at as usize..(at + count) as usize]
    }

    /// Element `n`'s attribute `name`, its name matched in any case as an HTML element's are.
    pub(crate) fn attribute(&self, n: u32, name: &str) -> Option<&'h str> {
        self.attributes(n)
            .iter()
            .find(|(written, _)| written.eq_ignore_ascii_case(name))
            .map(|(_, value)| *value)
    }

    /// Node `n`'s parent, if it is an element.
    pub(crate) fn parent_element(&self, n: u32) -> Option<u32> {
        let parent = self.tables.parent[n as usize];
        (parent != NONE && self.is_element(parent)).then_some(parent)
    }

    /// Node `n`'s children, in order.
    pub(crate) fn children(&self, n: u32) -> impl Iterator<Item = u32> + '_ {
        let first = self.tables.first[n as usize];
        std::iter::successors((first != NONE).then_some(first), |&c| {
            let next = self.tables.next[c as usize];
            (next != NONE).then_some(next)
        })
    }

    /// Node `n`'s child elements, in order.
    pub(crate) fn child_elements(&self, n: u32) -> impl Iterator<Item = u32> + '_ {
        self.children(n).filter(|&c| self.is_element(c))
    }

    /// The nodes under node `n`, in document order.
    pub(crate) fn descendants(&self, n: u32) -> std::ops::Range<u32> {
        n + 1..self.tables.end[n as usize]
    }

    /// One past the last node under node `n`.
    pub(crate) fn end(&self, n: u32) -> u32 {
        self.tables.end[n as usize]
    }

    /// The document's root element (`html`).
    pub(crate) fn root(&self) -> Option<u32> {
        self.child_elements(0).next()
    }

    /// The document's body: the root element's `body` or `frameset`, as the DOM's `document.body`
    /// gives it.
    pub(crate) fn body(&self) -> Option<u32> {
        let root = self.root()?;
        self.child_elements(root)
            .find(|&c| matches!(self.name(c), "body" | "frameset"))
    }
}
