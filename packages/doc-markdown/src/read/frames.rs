//! Frames a page writes into its iframes (`srcdoc`), read in as page content where they stand.

use std::io;

use ego_tree::iter::Edge;
use ego_tree::{NodeId, NodeRef};
use html5ever::serialize::{self, Serialize, SerializeOpts, Serializer, TraversalScope};
use scraper::node::Element;
use scraper::{ElementRef, Html, Node};
use url::Url;

use super::elements::html_tag;
use super::shadow::is_shadow_root;
use crate::address::{base_href, srcset, web_address};
use crate::caller::Stop;
use crate::cascade::Cascade;
use crate::text::is_blank;

/// The attributes that hold one address a reading of the page reads.
const ADDRESS_ATTRIBUTES: [&str; 4] = ["href", "src", "data-src", "poster"];

/// The attributes that hold a `srcset`'s list of addresses, and the one a lazy loader keeps.
const ADDRESS_LIST_ATTRIBUTES: [&str; 2] = ["srcset", "data-srcset"];

/// Whether an element is an iframe that writes its frame's document (`srcdoc`).
pub(crate) fn holds_frame(element: &Element) -> bool {
    html_tag(element) == "iframe" && element.attr("srcdoc").is_some()
}

/// Each iframe `srcdoc` frame read in place as page content, as the conversion does.
///
/// # Examples
///
/// ```
/// use doc_markdown::read_frames;
/// use scraper::{Html, Selector};
///
/// let mut html = Html::parse_document(
///     "<p>Plans</p><iframe srcdoc=\"<head><base href='https://widget.example/'></head>\
///      <body><a href='reviews'>Read our reviews</a></body>\">No frames here.</iframe>",
/// );
/// read_frames(&mut html);
/// let link = Selector::parse("iframe > a").unwrap();
/// let link = html.select(&link).next().unwrap();
/// assert_eq!(link.attr("href"), Some("https://widget.example/reviews"));
/// ```
pub fn read_frames(html: &mut Html) {
    let mut left = vec![html.tree.root().id()];
    while let Some(id) = left.pop() {
        let Some(node) = html.tree.get(id) else {
            continue;
        };
        let srcdoc = match node.value() {
            Node::Element(element) if holds_frame(element) => {
                element.attr("srcdoc").map(str::to_string)
            }
            Node::Element(element)
                if html_tag(element) == "template" && !is_shadow_root(element) =>
            {
                continue;
            }
            _ => None,
        };
        if let Some(srcdoc) = srcdoc {
            read_frame(html, id, &srcdoc);
        }
        if let Some(node) = html.tree.get(id) {
            left.extend(node.children().map(|child| child.id()));
        }
    }
}

/// An element's HTML, its own tags included.
///
/// # Examples
///
/// ```
/// use doc_markdown::{html_as_written, read_frames};
/// use scraper::{Html, Selector};
///
/// let mut html = Html::parse_document(
///     "<div><p>Plans</p><iframe srcdoc=\"<p>Rated</p>\"></iframe></div>",
/// );
/// read_frames(&mut html);
/// let div = Selector::parse("div").unwrap();
/// let div = html.select(&div).next().unwrap();
/// assert_eq!(
///     html_as_written(div),
///     "<div><p>Plans</p><iframe srcdoc=\"&lt;p&gt;Rated&lt;/p&gt;\"></iframe></div>"
/// );
/// ```
pub fn html_as_written(element: ElementRef<'_>) -> String {
    let opts = SerializeOpts {
        scripting_enabled: false,
        traversal_scope: TraversalScope::IncludeNode,
        create_missing_parent: false,
    };
    let mut written = Vec::new();
    serialize::serialize(&mut written, &AsWritten(*element), opts)
        .expect("written into memory, from a tree the parser made: nothing fails it");
    String::from_utf8(written).expect("the HTML serializer writes UTF-8 of UTF-8 text")
}

/// An element written as [`html_as_written`] writes it.
struct AsWritten<'a>(NodeRef<'a, Node>);

impl Serialize for AsWritten<'_> {
    fn serialize<S: Serializer>(
        &self,
        serializer: &mut S,
        _traversal_scope: TraversalScope,
    ) -> io::Result<()> {
        // The iframe whose frame is being passed over, until it closes.
        let mut holding: Option<NodeId> = None;
        for edge in self.0.traverse() {
            match edge {
                Edge::Open(node) => {
                    if holding.is_some() {
                        continue;
                    }
                    match node.value() {
                        Node::Doctype(doctype) => serializer.write_doctype(doctype.name())?,
                        Node::Comment(comment) => serializer.write_comment(comment)?,
                        Node::Text(text) => serializer.write_text(text)?,
                        Node::Element(element) => {
                            let attrs =
                                element.attrs.iter().map(|(name, value)| (name, &value[..]));
                            serializer.start_elem(element.name.clone(), attrs)?;
                            if holds_frame(element) {
                                holding = Some(node.id());
                            }
                        }
                        _ => {}
                    }
                }
                Edge::Close(node) => {
                    if holding.is_some_and(|iframe| iframe != node.id()) {
                        continue;
                    }
                    holding = None;
                    if let Some(element) = node.value().as_element() {
                        serializer.end_elem(element.name.clone())?;
                    }
                }
            }
        }
        Ok(())
    }
}

/// The frame's document `srcdoc` read into the iframe `iframe`.
fn read_frame(html: &mut Html, iframe: NodeId, srcdoc: &str) {
    let own: Vec<NodeId> = html
        .tree
        .get(iframe)
        .map_or_default(|iframe| iframe.children().map(|child| child.id()).collect());
    for child in own {
        if let Some(mut child) = html.tree.get_mut(child) {
            child.detach();
        }
    }
    let frame = Html::parse_document(srcdoc);
    let base = base_of(&frame);
    let Some(body) = body_of(frame.tree.root()) else {
        return;
    };
    // The frame's sheets cannot apply to the parent page. Use them while the table's
    // rows and columns are still in their own document.
    let cascade = Cascade::of(&frame, &Stop::new(None)).expect("an unstopped cascade");
    // Each node of the frame's body after the one before it, in its order, under the copy of its
    // parent.
    let mut left: Vec<(NodeRef<'_, Node>, NodeId)> =
        body.children().rev().map(|child| (child, iframe)).collect();
    while let Some((node, parent)) = left.pop() {
        let mut value = node.value().clone();
        if let Node::Element(element) = &mut value {
            if matches!(html_tag(element), "col" | "colgroup" | "td" | "th" | "tr")
                && cascade.not_displayed(node.id())
            {
                continue;
            }
            if let Some(base) = &base {
                resolve_addresses(element, base);
            }
        }
        let Some(mut parent) = html.tree.get_mut(parent) else {
            continue;
        };
        let copy = parent.append(value).id();
        left.extend(node.children().rev().map(|child| (child, copy)));
    }
}

/// A parsed document's body: its HTML element's `<body>`.
fn body_of(document: NodeRef<'_, Node>) -> Option<NodeRef<'_, Node>> {
    let is = |node: &NodeRef<'_, Node>, tag: &str| {
        node.value()
            .as_element()
            .is_some_and(|element| html_tag(element) == tag)
    };
    document
        .children()
        .find(|child| is(child, "html"))?
        .children()
        .find(|child| is(child, "body"))
}

/// The frame's own base: its first `<base href>`, where that writes an address whole.
fn base_of(frame: &Html) -> Option<Url> {
    base_href(frame).and_then(|href| Url::parse(href.trim_matches(is_blank)).ok())
}

/// An element's addresses ([`ADDRESS_ATTRIBUTES`], [`ADDRESS_LIST_ATTRIBUTES`]) made absolute
/// against `base`, each where it is an `http:` or `https:` one.
fn resolve_addresses(element: &mut Element, base: &Url) {
    for (name, value) in &mut element.attrs {
        if name.prefix.is_some() {
            continue;
        }
        let local: &str = &name.local;
        let resolved = if ADDRESS_ATTRIBUTES.contains(&local) {
            web_address(value, Some(base)).map(String::from)
        } else if ADDRESS_LIST_ATTRIBUTES.contains(&local) {
            Some(srcset_resolved(value, base))
        } else {
            None
        };
        if let Some(resolved) = resolved {
            *value = resolved.into();
        }
    }
}

/// A `srcset`'s addresses made absolute against `base`, each where it is an `http:` or `https:`
/// one, the rest of it as written.
fn srcset_resolved(list: &str, base: &Url) -> String {
    let mut written = String::with_capacity(list.len());
    let mut at = 0;
    for address in srcset::addresses(list) {
        written.push_str(&list[at..address.start]);
        let one = &list[address.clone()];
        match web_address(one, Some(base)) {
            Some(resolved) => written.push_str(resolved.as_str()),
            None => written.push_str(one),
        }
        at = address.end;
    }
    written.push_str(&list[at..]);
    written
}

#[cfg(test)]
#[path = "../../tests/unit/read/frames.rs"]
mod tests;
