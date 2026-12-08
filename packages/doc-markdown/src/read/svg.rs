//! Text labels of charts drawn as SVG.

use std::collections::HashSet;

use ego_tree::NodeRef;
use scraper::{Node, node::Element};

use crate::text::collapsed;

const NAMESPACE: &str = "http://www.w3.org/2000/svg";

pub(crate) fn is_root(element: &Element) -> bool {
    element.name() == "svg" && &*element.name.ns == NAMESPACE
}

/// Collect visible axis, legend and annotation text, ignoring icon titles and definitions.
pub(crate) fn labels(svg: NodeRef<'_, Node>) -> Option<String> {
    let mut labels = Vec::new();
    let mut unique = HashSet::new();
    let mut drawing = false;
    for node in svg.descendants() {
        let Some(element) = node.value().as_element() else {
            continue;
        };
        if &*element.name.ns != NAMESPACE {
            continue;
        }
        let tag = element.name();
        drawing |= matches!(
            tag,
            "path" | "rect" | "line" | "circle" | "polygon" | "polyline"
        );
        if tag != "text"
            || unpainted(node)
            || node
                .ancestors()
                .take_while(|n| n.id() != svg.id())
                .any(unpainted)
        {
            continue;
        }
        let written: String = node
            .descendants()
            .filter_map(|part| part.value().as_text().map(|text| text.text.as_ref()))
            .collect();
        let label = collapsed(&written);
        if !label.is_empty() && unique.insert(label.clone()) {
            labels.push(label);
        }
    }
    (drawing && labels.len() >= 2).then(|| labels.join(" · "))
}

fn unpainted(node: NodeRef<'_, Node>) -> bool {
    node.value().as_element().is_some_and(|element| {
        matches!(element.name(), "defs" | "symbol" | "clipPath" | "mask")
            || element.attr("display") == Some("none")
            || matches!(element.attr("visibility"), Some("hidden" | "collapse"))
    })
}
