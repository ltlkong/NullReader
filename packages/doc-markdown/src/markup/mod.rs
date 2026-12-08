//! The HTML of what a page shows ([`shown_html`]): its one reading written back as markup.

use std::io;

use ego_tree::NodeId;
use ego_tree::iter::Edge;
use html5ever::QualName;
use html5ever::serialize::{self, Serialize, SerializeOpts, Serializer, TraversalScope};
use scraper::Node;
use scraper::node::Element;

use crate::parsed::ParsedPage;
use crate::read::elements::html_tag;
use crate::read::{holds_frame, svg};

/// The charset the HTML is written in, which a `<meta charset>` of the page declares in it.
const CHARSET: &str = "utf-8";

/// What a `<meta http-equiv="Content-Type">` of the page declares in the HTML.
const CONTENT_TYPE: &str = "text/html; charset=utf-8";

/// The `<link>` relations that load what styles a page or runs in it, or prepare its loading.
const LOADING_LINKS: [&str; 6] = [
    "stylesheet",
    "preload",
    "modulepreload",
    "prefetch",
    "preconnect",
    "dns-prefetch",
];

/// The whole page as its one reading shows it, as HTML: every element the page shows, by its
/// markup and its own style ([`ParsedPage::shows`]), with what it holds, and nothing the page does
/// not show; its head's title, metadata and links but those that load or prepare a style sheet or a
/// script; each frame read into the page ([`crate::read_frames`]) in its iframe's place, as the
/// page's content, and each declarative shadow root drawn in its host; an `<svg>` it shows whole.
/// No script, style (element, sheet or `style` attribute), comment or event handler attribute
/// (`on…`) is written, nor a `nonce` or an `integrity`. It is written in UTF-8, which a
/// `<meta charset>` or a `<meta http-equiv="Content-Type">` of the page declares in it.
///
/// # Examples
///
/// ```
/// use doc_markdown::{ParseOptions, ParsedPage, shown_html};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/").unwrap();
/// let page = ParsedPage::parse(
///     "<html><head><title>Teas</title><style>.gone { display: none }</style></head>\
///      <body><nav><a href=\"/\">Home</a></nav><p onclick=\"buy()\">Green</p>\
///      <p class=gone>Old</p><!-- a note --><p hidden>Later</p></body></html>",
///     Some(&url),
///     &ParseOptions::default(),
/// )?;
/// assert_eq!(
///     shown_html(&page),
///     "<html><head><title>Teas</title></head>\
///      <body><nav><a href=\"/\">Home</a></nav><p>Green</p></body></html>"
/// );
/// # Ok::<(), doc_markdown::Stopped>(())
/// ```
pub fn shown_html(page: &ParsedPage) -> String {
    let opts = SerializeOpts {
        scripting_enabled: false,
        traversal_scope: TraversalScope::ChildrenOnly(None),
        create_missing_parent: false,
    };
    let mut written = Vec::new();
    serialize::serialize(&mut written, &Shown(page), opts)
        .expect("written into memory, from a tree the parser made: nothing fails it");
    String::from_utf8(written).expect("the HTML serializer writes UTF-8 of UTF-8 text")
}

/// A page written as [`shown_html`] writes it.
struct Shown<'a>(&'a ParsedPage);

/// The part of the page an element stands in, which says what of it is written.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Part {
    /// The page's content: what the page shows.
    Content,
    /// Its head: its title, metadata and links.
    Head,
    /// A drawing (`<svg>`) the page shows: all of it.
    Drawing,
}

/// An element being written.
#[derive(Clone, Copy, Debug)]
struct Open {
    /// Whether its own tags are written (a frame's iframe writes what it holds alone).
    tags: bool,
    /// The part what it holds stands in.
    part: Part,
}

impl Serialize for Shown<'_> {
    fn serialize<S: Serializer>(
        &self,
        serializer: &mut S,
        _traversal_scope: TraversalScope,
    ) -> io::Result<()> {
        let mut open: Vec<Open> = Vec::new();
        // The element passed over with what it holds, until it closes.
        let mut passing: Option<NodeId> = None;
        for edge in self.0.html.tree.root().traverse() {
            match edge {
                Edge::Open(node) => {
                    if passing.is_some() {
                        continue;
                    }
                    match node.value() {
                        Node::Doctype(doctype) => serializer.write_doctype(doctype.name())?,
                        Node::Text(text) => serializer.write_text(text)?,
                        Node::Element(element) => {
                            let part = open.last().map_or(Part::Content, |open| open.part);
                            match self.written(node.id(), element, part) {
                                Some(written) => {
                                    if written.tags {
                                        serializer.start_elem(
                                            element.name.clone(),
                                            attributes(element),
                                        )?;
                                    }
                                    open.push(written);
                                }
                                None => passing = Some(node.id()),
                            }
                        }
                        _ => {}
                    }
                }
                Edge::Close(node) => {
                    if let Some(passed) = passing {
                        if passed == node.id() {
                            passing = None;
                        }
                        continue;
                    }
                    if let Some(element) = node.value().as_element()
                        && open.pop().is_some_and(|open| open.tags)
                    {
                        serializer.end_elem(element.name.clone())?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl Shown<'_> {
    /// How the element `id` is written, standing in `part`: none when it is passed over with what
    /// it holds.
    fn written(&self, id: NodeId, element: &Element, part: Part) -> Option<Open> {
        let open = |tags, part| Some(Open { tags, part });
        match part {
            Part::Head if loads(element) => None,
            Part::Head => open(true, Part::Head),
            Part::Drawing if matches!(element.name(), "script" | "style") => None,
            Part::Drawing => open(true, Part::Drawing),
            Part::Content if html_tag(element) == "head" => open(true, Part::Head),
            Part::Content if !self.0.shown.contains(&id) => None,
            Part::Content if holds_frame(element) => open(false, Part::Content),
            Part::Content if svg::is_root(element) => open(true, Part::Drawing),
            Part::Content => open(true, Part::Content),
        }
    }
}

/// Whether an element of the head runs in the page, styles it or loads what does.
fn loads(element: &Element) -> bool {
    match html_tag(element) {
        "script" | "style" | "noscript" | "template" => true,
        "link" => element.attr("rel").is_some_and(|rel| {
            rel.split_ascii_whitespace().any(|rel| {
                LOADING_LINKS
                    .iter()
                    .any(|loading| rel.eq_ignore_ascii_case(loading))
            })
        }),
        _ => false,
    }
}

/// An element's attributes as written: none that styles it, handles an event or vouches for a
/// script or a sheet, and its charset declared as the one the HTML is written in.
fn attributes(element: &Element) -> impl Iterator<Item = (&QualName, &str)> {
    let is_meta = html_tag(element) == "meta";
    let declares_type = is_meta
        && element
            .attr("http-equiv")
            .is_some_and(|name| name.trim().eq_ignore_ascii_case("content-type"));
    element
        .attrs
        .iter()
        .filter(|(name, _)| is_written(name))
        .map(move |(name, value)| {
            let value: &str = match &*name.local {
                "charset" if is_meta => CHARSET,
                "content" if declares_type => CONTENT_TYPE,
                _ => value,
            };
            (name, value)
        })
}

/// Whether an attribute is written: not a style, an event handler (`on…`), a `nonce` or an
/// `integrity`.
fn is_written(name: &QualName) -> bool {
    let local: &str = &name.local;
    let handler = local
        .get(..2)
        .is_some_and(|on| on.eq_ignore_ascii_case("on"));
    !handler && !matches!(local, "style" | "nonce" | "integrity")
}

#[cfg(test)]
#[path = "../../tests/unit/markup/mod.rs"]
mod tests;
