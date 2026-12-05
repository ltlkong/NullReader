//! What a page declares the site is called, says of itself and paints itself in, in its tags
//! (`head.rs`) and the JSON-LD nodes that speak for the site (`site_nodes.rs`), each value with
//! where it was declared.

use std::collections::{HashMap, HashSet};

use html_markdown::Colour;

use super::head::Head;
use super::shape::{DeclaredColor, Sourced};
use super::site_nodes::{Role, SiteNode, texts_of};
use page_reading::collapsed;

/// Where a name is declared, in the order names are given.
const NAME_SOURCES: [&str; 6] = [
    "og:site_name",
    "application-name",
    "json-ld WebSite",
    "json-ld Organization",
    "json-ld publisher",
    "title",
];

/// Where a name is declared by a node of each role.
fn name_source(role: Role) -> &'static str {
    match role {
        Role::WebSite => "json-ld WebSite",
        Role::Organization => "json-ld Organization",
        Role::Publisher => "json-ld publisher",
    }
}

/// The names the site gives itself, from the page's tags and the site's JSON-LD nodes, by their
/// sources' order.
pub(super) fn names(head: &Head, site_nodes: &[SiteNode<'_>]) -> Vec<Sourced> {
    let mut declared: Vec<(&'static str, String)> = Vec::new();
    declared.extend(by("og:site_name", &head.open_graph("og:site_name")));
    declared.extend(by("application-name", &head.meta("application-name")));
    for SiteNode { role, node } in site_nodes {
        declared.extend(by(
            name_source(*role),
            texts_of(node.get("name")).as_slice(),
        ));
    }
    declared.extend(by("title", head.title().as_slice()));
    declared.sort_by_key(|(source, _)| NAME_SOURCES.iter().position(|named| named == source));
    grouped(declared)
}

/// The names the site declares for itself, lower case, to tell its logo by its alt.
pub(super) fn site_names(names: &[Sourced]) -> HashSet<String> {
    names
        .iter()
        .filter(|name| name.sources.iter().any(|source| *source != "title"))
        .map(|name| name.value.to_lowercase())
        .collect()
}

/// What the site says of itself, from the site's JSON-LD nodes and the page's tags.
pub(super) fn taglines(head: &Head, site_nodes: &[SiteNode<'_>]) -> Vec<Sourced> {
    let mut declared: Vec<(&'static str, String)> = Vec::new();
    for SiteNode { node, .. } in site_nodes {
        declared.extend(by(
            "json-ld slogan",
            texts_of(node.get("slogan")).as_slice(),
        ));
    }
    declared.extend(by("description", head.description().as_slice()));
    declared.extend(by("og:description", &head.open_graph("og:description")));
    grouped(declared)
}

/// The colours the page declares in its tags, as hex.
pub(super) fn colors(head: &Head) -> Vec<DeclaredColor> {
    let mask_icons: Vec<&str> = head
        .icons
        .iter()
        .filter(|icon| icon.rel == "mask-icon")
        .filter_map(|icon| icon.color.as_deref())
        .collect();
    by("theme-color", &head.meta("theme-color"))
        .chain(by(
            "msapplication-TileColor",
            &head.meta("msapplication-tilecolor"),
        ))
        .chain(by("mask-icon", mask_icons.as_slice()))
        .filter_map(|(source, value)| {
            Colour::parse(&value).map(|colour| DeclaredColor {
                color: colour.hex(),
                source,
            })
        })
        .collect()
}

/// Each of `values` with the source that declares it.
fn by<'a, S: AsRef<str>>(
    source: &'static str,
    values: &'a [S],
) -> impl Iterator<Item = (&'static str, String)> + 'a {
    values
        .iter()
        .map(move |value| (source, value.as_ref().to_string()))
}

/// Each value once, white space collapsed, with every source that declares it, in the order given.
fn grouped(declared: Vec<(&'static str, String)>) -> Vec<Sourced> {
    let mut values: Vec<Sourced> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for (source, written) in declared {
        let value = collapsed([written.as_str()]);
        if value.is_empty() {
            continue;
        }
        let entry = *at.entry(value.clone()).or_insert_with(|| {
            values.push(Sourced {
                value,
                sources: Vec::new(),
            });
            values.len() - 1
        });
        if !values[entry].sources.contains(&source) {
            values[entry].sources.push(source);
        }
    }
    values
}
