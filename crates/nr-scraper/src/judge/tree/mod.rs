//! The tree layer's interfaces: what the judge asks of a parsed document.
//!
//! The packages behind them ([`Packages`]) are named in `adapt` alone, so nothing else in the judge
//! depends on which they are.

mod adapt;

use std::any::Any;
use std::sync::Arc;

pub use self::adapt::packages;

/// A node of a [`Tree`]: its place in document order, the document's root being 0. A node's
/// descendants are the ids after it up to [`Tree::end`].
pub type NodeId = u32;

/// What a node of a [`Tree`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeKind {
    /// The root.
    Document,
    /// An element.
    Element,
    /// A run of text.
    Text,
    /// A comment, a doctype, a processing instruction: nothing a rule reads.
    Other,
}

/// A parsed document, as the judge reads one.
pub trait Tree: Send + Sync {
    /// How many nodes there are.
    fn len(&self) -> usize;
    /// What the node is.
    fn kind(&self, node: NodeId) -> NodeKind;
    /// The node's parent; none for the root.
    fn parent(&self, node: NodeId) -> Option<NodeId>;
    /// The node's next sibling; none for a last child.
    fn next_sibling(&self, node: NodeId) -> Option<NodeId>;
    /// The node's previous sibling; none for a first child.
    fn prev_sibling(&self, node: NodeId) -> Option<NodeId>;
    /// One past the node's last descendant.
    fn end(&self, node: NodeId) -> NodeId;
    /// An element's name, in lower case; "" for any other node.
    fn name(&self, node: NodeId) -> &str;
    /// How many attributes an element has.
    fn attribute_count(&self, node: NodeId) -> usize;
    /// An element's `index`th attribute: its name (lower case) and value.
    fn attribute(&self, node: NodeId, index: usize) -> Option<(&str, &str)>;
    /// A text node's text; "" for any other node.
    fn text(&self, node: NodeId) -> &str;
    /// The tree as its package made it, for a selector of the same package.
    fn as_any(&self) -> &dyn Any;

    /// Whether there are no nodes.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The node's first child; none when it has no children.
    fn first_child(&self, node: NodeId) -> Option<NodeId> {
        (self.end(node) > node + 1).then_some(node + 1)
    }

    /// An element's attribute by name.
    fn attr(&self, node: NodeId, name: &str) -> Option<&str> {
        (0..self.attribute_count(node))
            .filter_map(|i| self.attribute(node, i))
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v)
    }

    /// Whether the node is an element.
    fn is_element(&self, node: NodeId) -> bool {
        self.kind(node) == NodeKind::Element
    }
}

/// Parses documents into trees.
pub trait TreeBuilder: Send + Sync {
    /// The tree of the document `html`.
    fn parse(&self, html: &str) -> Box<dyn Tree>;
}

/// A compiled CSS selector.
pub trait Css: Send + Sync {
    /// The elements of `tree` it finds, in document order.
    fn select(&self, tree: &dyn Tree) -> Vec<NodeId>;
}

/// Compiles CSS selectors.
pub trait CssEngine: Send + Sync {
    /// `selector` compiled.
    ///
    /// # Errors
    /// A message naming `selector` and saying why, when it is not a selector the package can read.
    fn compile(&self, selector: &str) -> Result<Box<dyn Css>, String>;
}

/// A node as XPath has one: a tree's node, or an attribute of an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Item {
    /// A node of the tree.
    Node(NodeId),
    /// An attribute of an element.
    Attribute {
        /// The element the attribute is on.
        owner: NodeId,
        /// The attribute's place among the element's, as [`Tree::attribute`] counts them.
        index: u32,
    },
}

/// What an XPath expression, or one of its arguments, evaluates to.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A node-set.
    Nodes(Vec<Item>),
    /// A string.
    Text(String),
    /// A number.
    Number(f64),
    /// A boolean.
    Flag(bool),
}

impl Value {
    /// The tree nodes of a node-set (its attributes left out); none for any other value.
    pub fn nodes(&self) -> Vec<NodeId> {
        match self {
            Value::Nodes(items) => items
                .iter()
                .filter_map(|item| match item {
                    Item::Node(n) => Some(*n),
                    Item::Attribute { .. } => None,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// The value as XPath's `boolean()` reads it.
    pub fn truth(&self) -> bool {
        match self {
            Value::Nodes(items) => !items.is_empty(),
            Value::Text(text) => !text.is_empty(),
            Value::Number(n) => *n != 0.0 && !n.is_nan(),
            Value::Flag(flag) => *flag,
        }
    }
}

/// A value a `$variable` is given.
#[derive(Debug, Clone, PartialEq)]
pub enum Scalar {
    /// A string.
    Text(String),
    /// A number.
    Number(f64),
    /// A boolean.
    Flag(bool),
}

/// The arguments of a call of one of the judge's functions, each evaluated when asked for.
pub trait Args {
    /// How many arguments the call has.
    fn len(&self) -> usize;
    /// Whether the call has no argument.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Argument `index`.
    ///
    /// # Errors
    /// A message saying why, when the argument's expression fails as it is evaluated.
    fn value(&self, index: usize) -> Result<Value, String>;
    /// Argument `index` as XPath's `string()` reads it.
    ///
    /// # Errors
    /// A message saying why, when the argument's expression fails as it is evaluated.
    fn text(&self, index: usize) -> Result<String, String>;
    /// Argument `index` as XPath's `number()` reads it.
    ///
    /// # Errors
    /// A message saying why, when the argument's expression fails as it is evaluated.
    fn number(&self, index: usize) -> Result<f64, String>;
}

/// The functions an expression may call beside XPath 1.0's own: the judge's (`crate::judge::page`).
pub trait Functions: Sync {
    /// The call's value; `None` for a name that is no function of these.
    fn call(&self, name: &str, args: &dyn Args) -> Option<Result<Value, String>>;
}

/// A compiled XPath expression.
pub trait XPath: Send + Sync {
    /// The expression as its package compiled it, for the package's reader.
    fn as_any(&self) -> &dyn Any;
}

/// Evaluates expressions over one tree.
pub trait XPathReader {
    /// `expression` evaluated at the document's root; every variable it reads is in `variables`.
    ///
    /// # Errors
    /// A message saying why, when `expression` was compiled by another package or fails as it is
    /// evaluated.
    fn evaluate(
        &self,
        expression: &dyn XPath,
        variables: &[(String, Scalar)],
        functions: &dyn Functions,
    ) -> Result<Value, String>;
}

/// Compiles XPath expressions and reads trees with them.
pub trait XPathEngine: Send + Sync {
    /// `expression` compiled.
    ///
    /// # Errors
    /// The package's reason, when `expression` is not XPath it can read.
    fn compile(&self, expression: &str) -> Result<Box<dyn XPath>, String>;
    /// A reader of `tree`, with what the package keeps of the document made once for every
    /// expression it evaluates.
    fn reader<'t>(&self, tree: &'t dyn Tree) -> Box<dyn XPathReader + 't>;
}

/// The packages the tree layer works by, each behind its interface.
#[derive(Clone)]
pub struct Packages {
    /// Parses documents into trees.
    pub tree: Arc<dyn TreeBuilder>,
    /// Compiles CSS selectors.
    pub css: Arc<dyn CssEngine>,
    /// Compiles XPath expressions and reads trees with them.
    pub xpath: Arc<dyn XPathEngine>,
}

impl std::fmt::Debug for Packages {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Packages").finish_non_exhaustive()
    }
}

/// Packages of the tree layer written with no package, for this module's tests.
#[cfg(test)]
#[path = "../../../tests/support/judge/tree/plain.rs"]
mod plain;

#[cfg(test)]
#[path = "../../../tests/unit/judge/tree/mod.rs"]
mod tests;
