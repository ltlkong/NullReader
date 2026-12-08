//! A compact preorder index of the shown body elements ([`shown::shows`]) with parent/children
//! links, depth, subtree range, label and visible text size.

pub(crate) mod elements;
pub(crate) mod hash;
pub(crate) mod kind;
pub(crate) mod labels;
pub(crate) mod paths;
pub(crate) mod shown;

use doc_markdown::ParsedPage;
use scraper::{ElementRef, Node as HtmlNode};
use url::Url;

use labels::{Labels, class_stem};
use shown::shows;

/// Steps shown in a readable path.
pub(crate) const MAX_PATH_STEPS: usize = 16;

/// An element of the body, indexed.
#[derive(Debug)]
pub struct Node<'a> {
    /// The element.
    pub el: ElementRef<'a>,
    /// Its tag.
    pub tag: &'a str,
    /// Its parent's index; none for the body.
    pub parent: Option<usize>,
    /// Its children's indices, in order.
    pub children: Vec<usize>,
    /// How deep it stands below the body.
    pub depth: usize,
    /// One past the last descendant: the subtree is `ix..end`.
    pub end: usize,
    /// Interned `tag.class-stem`.
    pub label: u32,
    /// Whether the label carries a class stem (bare tags say little).
    pub classed: bool,
    /// Non-whitespace characters of visible text in the subtree.
    pub text_len: usize,
}

/// The body's elements indexed in document order.
#[derive(Debug)]
pub struct Dom<'a> {
    page: &'a ParsedPage,
    nodes: Vec<Node<'a>>,
}

impl<'a> Dom<'a> {
    /// Index the body of `page`, of what it shows as content; none indexed where it does not show
    /// its body.
    pub fn build(page: &'a ParsedPage) -> Self {
        let root = page.html().root_element();
        let body = root
            .child_elements()
            .find(|c| c.value().name() == "body")
            .unwrap_or(root);

        let mut labels = Labels::default();
        let mut nodes: Vec<Node<'a>> = Vec::new();
        let mut own_text = Vec::new();
        let mut stack = Vec::new();
        if shows(page, body) {
            stack.push((body, None::<usize>, 0usize));
        }
        while let Some((el, parent, depth)) = stack.pop() {
            let ix = nodes.len();
            let e = el.value();
            let stem = class_stem(e.attr("class"));
            nodes.push(Node {
                el,
                tag: e.name(),
                parent,
                children: Vec::new(),
                depth,
                end: ix + 1,
                label: labels.intern(e.name(), &stem),
                classed: !stem.is_empty(),
                text_len: 0,
            });
            own_text.push(direct_text_len(el));
            if let Some(p) = parent {
                nodes[p].children.push(ix);
            }
            // Reverse so children pop in document order.
            let mut child = el.last_child();
            while let Some(c) = child {
                if let Some(c_el) = ElementRef::wrap(c)
                    && shows(page, c_el)
                {
                    stack.push((c_el, Some(ix), depth + 1));
                }
                child = c.prev_sibling();
            }
        }

        // Children have larger indices than their parent.
        for ix in (0..nodes.len()).rev() {
            let node = &mut nodes[ix];
            node.text_len += own_text[ix];
            let (end, text, parent) = (node.end, node.text_len, node.parent);
            if let Some(p) = parent {
                let parent = &mut nodes[p];
                parent.end = parent.end.max(end);
                parent.text_len += text;
            }
        }
        Dom { page, nodes }
    }

    /// The page indexed.
    pub fn page(&self) -> &'a ParsedPage {
        self.page
    }

    /// How many elements are indexed.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether no element is indexed.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// The element at index `ix`.
    pub fn node(&self, ix: usize) -> &Node<'a> {
        &self.nodes[ix]
    }

    /// Base for resolving relative URLs ([`ParsedPage::base`]); none for a page with no address
    /// that names no base whole.
    pub fn base(&self) -> Option<&'a Url> {
        self.page.base()
    }

    /// `ix` and its ancestors, nearest first.
    pub fn ancestors(&self, ix: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(ix), |&i| self.nodes[i].parent)
    }

    /// Lowest common ancestor of two nodes.
    pub fn lca(&self, mut a: usize, mut b: usize) -> usize {
        while self.nodes[a].depth > self.nodes[b].depth {
            a = self.nodes[a].parent.unwrap_or(a);
        }
        while self.nodes[b].depth > self.nodes[a].depth {
            b = self.nodes[b].parent.unwrap_or(b);
        }
        while a != b {
            match (self.nodes[a].parent, self.nodes[b].parent) {
                (Some(pa), Some(pb)) => (a, b) = (pa, pb),
                _ => break,
            }
        }
        a
    }

    /// The child of `ancestor` on the way down to `ix` (`ix` itself when it is a direct child).
    pub fn branch_below(&self, ancestor: usize, ix: usize) -> usize {
        self.ancestors(ix)
            .find(|&a| self.nodes[a].parent == Some(ancestor))
            .unwrap_or(ix)
    }

    /// Readable DOM path of a list container, e.g. `html>body>main>ul.grid>`.
    pub fn readable_path(&self, ix: usize) -> String {
        let mut steps: Vec<String> = self.ancestors(ix).map(|a| step(self.nodes[a].el)).collect();
        if self.nodes.first().is_some_and(|first| first.tag != "html") {
            steps.push("html".into());
        }
        steps.reverse();
        if steps.len() > MAX_PATH_STEPS {
            let tail = steps.split_off(steps.len() - (MAX_PATH_STEPS - 3));
            steps.truncate(2);
            steps.push("\u{2026}".into());
            steps.extend(tail);
        }
        let mut path = steps.join(">");
        path.push('>');
        path
    }
}

fn step(el: ElementRef<'_>) -> String {
    let e = el.value();
    // The attribute's first token: `classes()` does not keep source order.
    match (
        e.attr("class")
            .and_then(|c| c.split_ascii_whitespace().next()),
        e.id(),
    ) {
        (Some(class), _) => format!("{}.{class}", e.name()),
        (None, Some(id)) => format!("{}#{id}", e.name()),
        (None, None) => e.name().to_string(),
    }
}

fn direct_text_len(el: ElementRef<'_>) -> usize {
    el.children()
        .filter_map(|c| match c.value() {
            HtmlNode::Text(t) => Some(t.chars().filter(|ch| !ch.is_whitespace()).count()),
            _ => None,
        })
        .sum()
}

#[cfg(test)]
#[path = "../../tests/unit/dom/mod.rs"]
mod tests;
