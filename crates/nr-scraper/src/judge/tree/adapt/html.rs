//! `scraper`'s parse of a document as the judge's tree.

use std::any::Any;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use scraper::{ElementRef, Html, Node, Selector};

use crate::judge::tree::{NodeId, NodeKind, Tree, TreeBuilder};

const NONE: u32 = u32::MAX;

/// A piece of the tree's one string.
#[derive(Clone, Copy, Default)]
struct Span {
    at: u32,
    len: u32,
}

struct Record {
    kind: NodeKind,
    parent: u32,
    next: u32,
    prev: u32,
    end: u32,
    /// An element's name, a text's data.
    text: Span,
    attributes_at: u32,
    attributes: u32,
}

pub(super) struct HtmlTree {
    nodes: Vec<Record>,
    attributes: Vec<(Span, Span)>,
    strings: String,
    /// The parse, for selectors.
    html: Mutex<Html>,
    /// Each node of the parse, by the order it was made in: its id here (`NONE` for a template's
    /// fragment).
    made: Vec<u32>,
}

pub(super) struct Builder;

impl TreeBuilder for Builder {
    fn parse(&self, html: &str) -> Box<dyn Tree> {
        Box::new(HtmlTree::new(Html::parse_document(html)))
    }
}

/// The nodes of a parse by their ids, which are ordered as the nodes were made.
struct Made<I>(Vec<I>);

impl<I: Ord> Made<I> {
    /// The place of `id`; `guess` is where it is when nodes were made in document order, as nearly
    /// all are.
    fn place(&self, id: &I, guess: usize) -> usize {
        if self.0.get(guess) == Some(id) {
            return guess;
        }
        self.0
            .binary_search(id)
            .expect("a node of the tree is among its nodes")
    }
}

#[derive(Default)]
struct Tables<'a> {
    nodes: Vec<Record>,
    last_child: Vec<u32>,
    attributes: Vec<(Span, Span)>,
    strings: String,
    names: HashMap<&'a str, Span>,
}

impl<'a> Tables<'a> {
    fn string(&mut self, text: &str) -> Span {
        let at = self.strings.len() as u32;
        self.strings.push_str(text);
        Span {
            at,
            len: text.len() as u32,
        }
    }

    /// A name, kept once however many nodes carry it.
    fn name(&mut self, name: &'a str) -> Span {
        if let Some(span) = self.names.get(name) {
            return *span;
        }
        let span = self.string(name);
        self.names.insert(name, span);
        span
    }

    fn node(&mut self, kind: NodeKind, parent: u32, text: Span) -> u32 {
        let id = self.nodes.len() as u32;
        let mut prev = NONE;
        if parent != NONE {
            prev = std::mem::replace(&mut self.last_child[parent as usize], id);
            if prev != NONE {
                self.nodes[prev as usize].next = id;
            }
        }
        self.nodes.push(Record {
            kind,
            parent,
            next: NONE,
            prev,
            end: id + 1,
            text,
            attributes_at: self.attributes.len() as u32,
            attributes: 0,
        });
        self.last_child.push(NONE);
        id
    }
}

impl HtmlTree {
    fn new(html: Html) -> Self {
        enum Step<N> {
            Open(N, u32),
            Close(u32),
        }

        let made = Made(html.tree.nodes().map(|n| n.id()).collect());
        let mut order = vec![NONE; made.0.len()];
        let mut t = Tables::default();
        let mut stack = vec![Step::Open(html.tree.root(), NONE)];
        let mut guess = 0;
        while let Some(step) = stack.pop() {
            let (node, parent) = match step {
                Step::Close(id) => {
                    t.nodes[id as usize].end = t.nodes.len() as u32;
                    continue;
                }
                Step::Open(node, parent) => (node, parent),
            };
            let place = made.place(&node.id(), guess);
            guess = place + 1;
            let id = match node.value() {
                // A template's content stands under the template.
                Node::Fragment if parent != NONE => parent,
                Node::Document | Node::Fragment => {
                    t.node(NodeKind::Document, parent, Span::default())
                }
                Node::Text(text) => {
                    let span = t.string(&text.text);
                    t.node(NodeKind::Text, parent, span)
                }
                Node::Element(element) => {
                    let name = t.name(&element.name.local);
                    let id = t.node(NodeKind::Element, parent, name);
                    for (name, value) in &element.attrs {
                        let name = match &name.prefix {
                            Some(prefix) => {
                                let qualified = format!("{}:{}", &**prefix, &*name.local);
                                t.string(&qualified)
                            }
                            None => t.name(&name.local),
                        };
                        let value = t.string(value);
                        t.attributes.push((name, value));
                    }
                    t.nodes[id as usize].attributes =
                        t.attributes.len() as u32 - t.nodes[id as usize].attributes_at;
                    id
                }
                Node::Doctype(_) | Node::Comment(_) | Node::ProcessingInstruction(_) => {
                    t.node(NodeKind::Other, parent, Span::default())
                }
            };
            if !matches!(node.value(), Node::Fragment) || parent == NONE {
                order[place] = id;
                stack.push(Step::Close(id));
            }
            let mut child = node.last_child();
            while let Some(c) = child {
                stack.push(Step::Open(c, id));
                child = c.prev_sibling();
            }
        }
        let Tables {
            nodes,
            attributes,
            strings,
            ..
        } = t;
        Self {
            nodes,
            attributes,
            strings,
            html: Mutex::new(html),
            made: order,
        }
    }

    fn span(&self, span: Span) -> &str {
        &self.strings[span.at as usize..(span.at + span.len) as usize]
    }

    fn link(id: u32) -> Option<NodeId> {
        (id != NONE).then_some(id)
    }

    fn html(&self) -> MutexGuard<'_, Html> {
        self.html.lock().expect("html lock")
    }

    /// The elements `selector` matches, in document order.
    pub(super) fn select(&self, selector: &Selector) -> Vec<NodeId> {
        let html = self.html();
        let mut found: Vec<NodeId> = html
            .tree
            .nodes()
            .enumerate()
            .filter_map(|(place, node)| {
                // A node the parser made and left out of the document is none of the tree's.
                let id = Some(self.made[place]).filter(|id| *id != NONE)?;
                let element = ElementRef::wrap(node)?;
                selector.matches(&element).then_some(id)
            })
            .collect();
        found.sort_unstable();
        found
    }
}

impl Tree for HtmlTree {
    fn len(&self) -> usize {
        self.nodes.len()
    }

    fn kind(&self, node: NodeId) -> NodeKind {
        self.nodes[node as usize].kind
    }

    fn parent(&self, node: NodeId) -> Option<NodeId> {
        Self::link(self.nodes[node as usize].parent)
    }

    fn next_sibling(&self, node: NodeId) -> Option<NodeId> {
        Self::link(self.nodes[node as usize].next)
    }

    fn prev_sibling(&self, node: NodeId) -> Option<NodeId> {
        Self::link(self.nodes[node as usize].prev)
    }

    fn end(&self, node: NodeId) -> NodeId {
        self.nodes[node as usize].end
    }

    fn name(&self, node: NodeId) -> &str {
        let record = &self.nodes[node as usize];
        match record.kind {
            NodeKind::Element => self.span(record.text),
            _ => "",
        }
    }

    fn attribute_count(&self, node: NodeId) -> usize {
        self.nodes[node as usize].attributes as usize
    }

    fn attribute(&self, node: NodeId, index: usize) -> Option<(&str, &str)> {
        let record = &self.nodes[node as usize];
        if index >= record.attributes as usize {
            return None;
        }
        let (name, value) = self.attributes[record.attributes_at as usize + index];
        Some((self.span(name), self.span(value)))
    }

    fn text(&self, node: NodeId) -> &str {
        let record = &self.nodes[node as usize];
        match record.kind {
            NodeKind::Text => self.span(record.text),
            _ => "",
        }
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}
