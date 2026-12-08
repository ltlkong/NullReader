//! XPath 1.0 over the page's nodes (`parsec-xpath`), read as the judge reads an HTML page.

use parsec_xpath as px;

use super::{Found, Item, Kind, NONE, NodeTable, Tables};

/// What `expression` finds on the page.
pub(crate) fn evaluate(dom: &NodeTable<'_>, expression: &str) -> Result<Found, String> {
    let compiled = px::XPath::new(expression).map_err(|err| err.reason)?;
    let tables = dom.tables();
    let index = px::Index::build(tables, &[0]);
    let doc = px::Doc::new(tables, &index);
    let value = compiled
        .evaluate(doc, 0, &[], &[], &px::NoExtensions)
        .map_err(|err| err.reason)?;
    Ok(match value {
        px::Value::Nodes(items) => Found::Nodes(
            items
                .into_iter()
                .filter_map(|item| match item {
                    px::Item::Node(n) => Some(Item::Node(n)),
                    px::Item::Attr { owner, index } => Some(Item::Attribute { owner, index }),
                    // HTML declares no namespace.
                    px::Item::Ns { .. } => None,
                })
                .collect(),
        ),
        px::Value::Str(text) => Found::Value(text.into_owned()),
        px::Value::Num(n) => Found::Value(number_text(n)),
        px::Value::Bool(flag) => Found::Value(flag.to_string()),
    })
}

/// A number written as XPath's `string()` writes it.
fn number_text(n: f64) -> String {
    if n.is_nan() {
        "NaN".into()
    } else if n.is_infinite() {
        if n > 0.0 { "Infinity" } else { "-Infinity" }.into()
    } else if n == 0.0 {
        "0".into()
    } else {
        // No exponent and no trailing `.0`, as XPath writes a number.
        format!("{n}")
    }
}

fn link(n: u32) -> Option<px::NodeId> {
    (n != NONE).then_some(n)
}

impl px::Tree for Tables<'_> {
    fn len(&self) -> usize {
        self.kind.len()
    }

    fn kind(&self, n: px::NodeId) -> px::NodeType {
        match self.kind[n as usize] {
            Kind::Document => px::NodeType::Document,
            Kind::Element => px::NodeType::Element,
            Kind::Text => px::NodeType::Text,
            Kind::Comment => px::NodeType::Comment,
            Kind::Doctype => px::NodeType::Doctype,
            Kind::Instruction => px::NodeType::ProcessingInstruction,
        }
    }

    fn parent(&self, n: px::NodeId) -> Option<px::NodeId> {
        link(self.parent[n as usize])
    }

    fn first_child(&self, n: px::NodeId) -> Option<px::NodeId> {
        link(self.first[n as usize])
    }

    fn next_sibling(&self, n: px::NodeId) -> Option<px::NodeId> {
        link(self.next[n as usize])
    }

    fn prev_sibling(&self, n: px::NodeId) -> Option<px::NodeId> {
        link(self.prev[n as usize])
    }

    fn qualified_name(&self, n: px::NodeId) -> &str {
        self.element_name(n)
    }

    fn local_name(&self, n: px::NodeId) -> &str {
        self.element_name(n)
    }

    fn namespace_uri(&self, _: px::NodeId) -> &'static str {
        ""
    }

    fn tag_key(&self, n: px::NodeId) -> px::TagKey<'_> {
        px::TagKey::Name(self.element_name(n))
    }

    fn attribute_count(&self, n: px::NodeId) -> u32 {
        self.attrs[n as usize].1
    }

    fn attribute(&self, n: px::NodeId, i: u32) -> Option<px::Attr<'_>> {
        let (at, count) = self.attrs[n as usize];
        (i < count).then(|| {
            let (name, value) = self.attributes[(at + i) as usize];
            px::Attr {
                qualified_name: name,
                local_name: name,
                namespace_uri: "",
                value,
            }
        })
    }

    fn data(&self, n: px::NodeId) -> &str {
        match self.kind[n as usize] {
            Kind::Text | Kind::Comment | Kind::Instruction => self.text[n as usize],
            _ => "",
        }
    }

    fn pi_target(&self, n: px::NodeId) -> Option<&str> {
        (self.kind[n as usize] == Kind::Instruction).then(|| self.target[n as usize])
    }

    fn is_xml(&self) -> bool {
        false
    }

    fn id(&self, n: px::NodeId) -> Option<&str> {
        self.attribute_named(n, "id")
    }

    fn lang(&self, n: px::NodeId) -> Option<&str> {
        self.attribute_named(n, "lang")
    }
}

impl Tables<'_> {
    /// An element's name; nothing for any other node.
    fn element_name(&self, n: px::NodeId) -> &str {
        if self.kind[n as usize] == Kind::Element {
            self.text[n as usize]
        } else {
            ""
        }
    }

    fn attribute_named(&self, n: px::NodeId, name: &str) -> Option<&str> {
        let (at, count) = self.attrs[n as usize];
        self.attributes[at as usize..(at + count) as usize]
            .iter()
            .find(|(written, _)| *written == name)
            .map(|(_, value)| *value)
    }
}
