//! `parsec-xpath` evaluating XPath 1.0 over the judge's tree.

use std::any::Any;
use std::borrow::Cow;

use parsec_xpath as px;

use crate::judge::tree::{
    Args, Functions, Item, NodeId, NodeKind, Scalar, Tree, Value, XPath, XPathEngine, XPathReader,
};

pub(super) struct Engine;

struct Compiled(px::XPath);

impl XPath for Compiled {
    fn as_any(&self) -> &dyn Any {
        self
    }
}

impl XPathEngine for Engine {
    fn compile(&self, expression: &str) -> Result<Box<dyn XPath>, String> {
        px::XPath::new(expression)
            .map(|x| Box::new(Compiled(x)) as Box<dyn XPath>)
            .map_err(|e| e.reason)
    }

    fn reader<'t>(&self, tree: &'t dyn Tree) -> Box<dyn XPathReader + 't> {
        let over = Over(tree);
        let index = px::Index::build(&over, &[0]);
        Box::new(Reader { over, index })
    }
}

/// The judge's tree as the package reads one.
struct Over<'t>(&'t dyn Tree);

impl px::Tree for Over<'_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn kind(&self, n: px::NodeId) -> px::NodeType {
        match self.0.kind(n) {
            NodeKind::Document => px::NodeType::Document,
            NodeKind::Element => px::NodeType::Element,
            NodeKind::Text => px::NodeType::Text,
            NodeKind::Other => px::NodeType::Comment,
        }
    }

    fn parent(&self, n: px::NodeId) -> Option<px::NodeId> {
        self.0.parent(n)
    }

    fn first_child(&self, n: px::NodeId) -> Option<px::NodeId> {
        self.0.first_child(n)
    }

    fn next_sibling(&self, n: px::NodeId) -> Option<px::NodeId> {
        self.0.next_sibling(n)
    }

    fn prev_sibling(&self, n: px::NodeId) -> Option<px::NodeId> {
        self.0.prev_sibling(n)
    }

    fn qualified_name(&self, n: px::NodeId) -> &str {
        self.0.name(n)
    }

    fn local_name(&self, n: px::NodeId) -> &str {
        self.0.name(n)
    }

    fn namespace_uri(&self, _: px::NodeId) -> &'static str {
        ""
    }

    fn tag_key(&self, n: px::NodeId) -> px::TagKey<'_> {
        px::TagKey::Name(self.0.name(n))
    }

    fn attribute_count(&self, n: px::NodeId) -> u32 {
        self.0.attribute_count(n) as u32
    }

    fn attribute(&self, n: px::NodeId, i: u32) -> Option<px::Attr<'_>> {
        self.0
            .attribute(n, i as usize)
            .map(|(name, value)| px::Attr {
                qualified_name: name,
                local_name: name,
                namespace_uri: "",
                value,
            })
    }

    fn data(&self, n: px::NodeId) -> &str {
        self.0.text(n)
    }

    fn pi_target(&self, _: px::NodeId) -> Option<&str> {
        None
    }

    fn is_xml(&self) -> bool {
        false
    }

    fn id(&self, n: px::NodeId) -> Option<&str> {
        self.0.attr(n, "id")
    }

    fn lang(&self, n: px::NodeId) -> Option<&str> {
        self.0.attr(n, "lang")
    }
}

struct Reader<'t> {
    over: Over<'t>,
    index: px::Index,
}

impl XPathReader for Reader<'_> {
    fn evaluate(
        &self,
        expression: &dyn XPath,
        variables: &[(String, Scalar)],
        functions: &dyn Functions,
    ) -> Result<Value, String> {
        let Some(Compiled(expression)) = expression.as_any().downcast_ref() else {
            return Err("the expression was compiled by another package".into());
        };
        let variables: Vec<(String, px::XValue)> = variables
            .iter()
            .map(|(name, value)| {
                let value = match value {
                    Scalar::Text(t) => px::XValue::Str(t.clone()),
                    Scalar::Number(n) => px::XValue::Num(*n),
                    Scalar::Flag(f) => px::XValue::Bool(*f),
                };
                (name.clone(), value)
            })
            .collect();
        let doc = px::Doc::new(&self.over, &self.index);
        expression
            .evaluate(doc, 0, &variables, &[], &Extensions(functions))
            .map(ours)
            .map_err(|e| e.reason)
    }
}

fn ours(value: px::Value<'_>) -> Value {
    match value {
        px::Value::Nodes(items) => Value::Nodes(
            items
                .into_iter()
                .filter_map(|item| match item {
                    px::Item::Node(n) => Some(Item::Node(n)),
                    px::Item::Attr { owner, index } => Some(Item::Attribute { owner, index }),
                    px::Item::Ns { .. } => None,
                })
                .collect(),
        ),
        px::Value::Str(text) => Value::Text(text.into_owned()),
        px::Value::Num(n) => Value::Number(n),
        px::Value::Bool(flag) => Value::Flag(flag),
    }
}

fn theirs<'a>(value: Value) -> px::Value<'a> {
    match value {
        Value::Nodes(items) => px::Value::Nodes(
            items
                .into_iter()
                .map(|item| match item {
                    Item::Node(n) => px::Item::Node(n as NodeId),
                    Item::Attribute { owner, index } => px::Item::Attr { owner, index },
                })
                .collect(),
        ),
        Value::Text(text) => px::Value::Str(Cow::Owned(text)),
        Value::Number(n) => px::Value::Num(n),
        Value::Flag(flag) => px::Value::Bool(flag),
    }
}

/// The judge's functions as the package's extensions.
struct Extensions<'f>(&'f dyn Functions);

impl px::Extensions for Extensions<'_> {
    fn call<'a>(
        &self,
        name: &str,
        args: &px::Args<'_, 'a>,
    ) -> Option<Result<px::Value<'a>, String>> {
        self.0
            .call(name, &Arguments(args))
            .map(|value| value.map(theirs))
    }
}

struct Arguments<'x, 'c, 'a>(&'x px::Args<'c, 'a>);

impl Args for Arguments<'_, '_, '_> {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn value(&self, index: usize) -> Result<Value, String> {
        self.0.value(index).map(ours)
    }

    fn text(&self, index: usize) -> Result<String, String> {
        self.0.string(index)
    }

    fn number(&self, index: usize) -> Result<f64, String> {
        Ok(match self.0.value(index)? {
            px::Value::Num(n) => n,
            px::Value::Bool(flag) => f64::from(u8::from(flag)),
            _ => self.0.string(index)?.trim().parse().unwrap_or(f64::NAN),
        })
    }
}
