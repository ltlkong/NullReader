//! The nodes of a page's JSON-LD that speak for the site itself, read as written.

use scraper::{Html, Node};
use serde_json::{Map, Value};

use page_reading::{elements, is_html_named};

/// The type of a script of JSON-LD.
const JSON_LD_TYPE: &str = "application/ld+json";

/// schema.org's types of organization that a site is.
const ORGANIZATION_TYPES: [&str; 7] = [
    "Organization",
    "Corporation",
    "NGO",
    "OnlineBusiness",
    "OnlineStore",
    "Airline",
    "Consortium",
];

/// Why a node speaks for the site.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Role {
    /// It is the `WebSite` at the top of a block.
    WebSite,
    /// It is an Organization at the top of a block.
    Organization,
    /// It is a `publisher`.
    Publisher,
}

impl Role {
    /// As the output names it.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::WebSite => "WebSite",
            Self::Organization => "Organization",
            Self::Publisher => "publisher",
        }
    }
}

/// A node that speaks for the site, and why.
#[derive(Debug)]
pub(super) struct SiteNode<'a> {
    pub role: Role,
    pub node: &'a Map<String, Value>,
}

/// The page's JSON-LD blocks, in page order, each parsed as written; one that is no JSON is left
/// out.
pub(super) fn blocks_of(html: &Html) -> Vec<Value> {
    elements(html.root_element())
        .filter(|element| {
            is_html_named(*element, "script")
                && element
                    .attr("type")
                    .is_some_and(|kind| kind.trim().eq_ignore_ascii_case(JSON_LD_TYPE))
        })
        .filter_map(|script| {
            let text: String = script
                .children()
                .filter_map(|child| match child.value() {
                    Node::Text(text) => Some(&*text.text),
                    _ => None,
                })
                .collect();
            serde_json::from_str(&text).ok()
        })
        .collect()
}

/// The nodes of the blocks that speak for the site (see the module's comment), in page order.
pub(super) fn site_nodes(blocks: &[Value]) -> Vec<SiteNode<'_>> {
    let mut nodes: Vec<SiteNode<'_>> = Vec::new();
    for block in blocks {
        top_nodes(block, &mut |node| {
            if let Some(role) = top_role(node) {
                nodes.push(SiteNode { role, node });
            }
        });
    }
    for block in blocks {
        publishers_under(block, &mut nodes);
    }
    nodes
}

/// Each of a block's top-level nodes, as JSON-LD reads them.
fn top_nodes<'a>(block: &'a Value, each: &mut impl FnMut(&'a Map<String, Value>)) {
    match block {
        Value::Array(members) => {
            for member in members {
                top_nodes(member, each);
            }
        }
        Value::Object(node) => {
            each(node);
            if let Some(Value::Array(graph)) = node.get("@graph") {
                for member in graph {
                    top_nodes(member, each);
                }
            }
        }
        _ => {}
    }
}

/// The role of a block's own node; none for one that is neither a `WebSite` nor an organization.
fn top_role(node: &Map<String, Value>) -> Option<Role> {
    let types = types_of(node);
    if types.contains(&"WebSite") {
        return Some(Role::WebSite);
    }
    types
        .iter()
        .any(|kind| ORGANIZATION_TYPES.contains(kind) || kind.ends_with("Organization"))
        .then_some(Role::Organization)
}

/// A node's types by their local names: what follows its vocabulary's IRI or prefix.
fn types_of(node: &Map<String, Value>) -> Vec<&str> {
    fn local(kind: &str) -> &str {
        kind.rfind(['/', ':', '#'])
            .map_or(kind, |at| &kind[at + 1..])
    }
    match node.get("@type") {
        Some(Value::String(kind)) => vec![local(kind)],
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).map(local).collect(),
        _ => Vec::new(),
    }
}

/// Every `publisher` node at any depth under `value`, in document order.
fn publishers_under<'a>(value: &'a Value, into: &mut Vec<SiteNode<'a>>) {
    match value {
        Value::Array(members) => {
            for member in members {
                publishers_under(member, into);
            }
        }
        Value::Object(node) => {
            let own: &[Value] = match node.get("publisher") {
                Some(Value::Array(publishers)) => publishers,
                Some(publisher) => std::slice::from_ref(publisher),
                None => &[],
            };
            into.extend(
                own.iter()
                    .filter_map(Value::as_object)
                    .map(|node| SiteNode {
                        role: Role::Publisher,
                        node,
                    }),
            );
            for inner in node.values() {
                publishers_under(inner, into);
            }
        }
        _ => {}
    }
}

/// The texts a JSON-LD property gives.
pub(super) fn texts_of(value: Option<&Value>) -> Vec<String> {
    let items: &[Value] = match value {
        Some(Value::Array(items)) => items,
        Some(item) => std::slice::from_ref(item),
        None => &[],
    };
    items
        .iter()
        .filter_map(|item| match item {
            Value::Object(node) => node.get("@value"),
            item => Some(item),
        })
        .filter_map(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
        .collect()
}
