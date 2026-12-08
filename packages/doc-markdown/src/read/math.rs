//! Presentation MathML that can be written as inline HTML in Markdown.

use std::fmt::Write as _;

use ego_tree::NodeRef;
use scraper::{Node, node::Element};

use super::{Reading, State};
use crate::text::html_literal;

const NAMESPACE: &str = "http://www.w3.org/1998/Math/MathML";

pub(crate) struct Math {
    pub(crate) markup: String,
    pub(crate) text: String,
    pub(crate) block: bool,
}

pub(crate) fn read(
    root: NodeRef<'_, Node>,
    element: &Element,
    reading: &Reading<'_>,
) -> Option<Math> {
    if name(element) != Some("math") {
        return None;
    }
    let mut markup = String::new();
    let mut text = String::new();
    let mut left = vec![(root, false)];
    while let Some((node, closing)) = left.pop() {
        match node.value() {
            Node::Element(element) => {
                let shown = reading
                    .facts(node)
                    .is_some_and(|facts| facts.state == State::Shown);
                if !shown || matches!(element.name(), "annotation" | "annotation-xml") {
                    continue;
                }
                let Some(tag) = name(element) else {
                    // Let the regular reader preserve content in a foreign or unsupported node.
                    return None;
                };
                if closing {
                    write!(markup, "</{tag}>").expect("writes to a string");
                } else {
                    write!(markup, "<{tag}").expect("writes to a string");
                    for (key, value) in element
                        .attrs()
                        .filter(|(name, _)| presentation_attribute(name))
                    {
                        write!(markup, " {key}=\"").expect("writes to a string");
                        html_literal(&mut markup, value);
                        markup.push('"');
                    }
                    markup.push('>');
                    left.push((node, true));
                    left.extend(node.children().rev().map(|child| (child, false)));
                }
            }
            Node::Text(words) if reading.text_shown(node) => {
                html_literal(&mut markup, &words.text);
                text.push_str(&words.text);
            }
            _ => {}
        }
    }
    Some(Math {
        markup,
        text,
        block: element.attr("display") == Some("block"),
    })
}

fn name(element: &Element) -> Option<&str> {
    let tag = element.name();
    let namespace: &str = &element.name.ns;
    // Alternate annotations and foreign subtrees are instructions or equivalents, not part of
    // the displayed expression. The presentation tree has no executable or fetching elements.
    (namespace == NAMESPACE
        && matches!(
            tag,
            "math"
                | "semantics"
                | "mi"
                | "mn"
                | "mo"
                | "mtext"
                | "mspace"
                | "ms"
                | "mrow"
                | "mfrac"
                | "msqrt"
                | "mroot"
                | "mstyle"
                | "merror"
                | "mpadded"
                | "mphantom"
                | "mfenced"
                | "menclose"
                | "msub"
                | "msup"
                | "msubsup"
                | "munder"
                | "mover"
                | "munderover"
                | "mmultiscripts"
                | "mprescripts"
                | "none"
                | "mtable"
                | "mtr"
                | "mlabeledtr"
                | "mtd"
                | "mstack"
                | "mlongdiv"
                | "msgroup"
                | "msrow"
                | "mscarries"
                | "mscarry"
                | "msline"
        ))
    .then_some(tag)
}

fn presentation_attribute(name: &str) -> bool {
    matches!(
        name,
        "display"
            | "displaystyle"
            | "scriptlevel"
            | "mathvariant"
            | "mathsize"
            | "mathcolor"
            | "mathbackground"
            | "dir"
            | "alttext"
            | "aria-label"
            | "form"
            | "fence"
            | "separator"
            | "lspace"
            | "rspace"
            | "stretchy"
            | "symmetric"
            | "maxsize"
            | "minsize"
            | "largeop"
            | "movablelimits"
            | "accent"
            | "accentunder"
            | "linethickness"
            | "numalign"
            | "denomalign"
            | "bevelled"
            | "notation"
            | "width"
            | "height"
            | "depth"
            | "voffset"
            | "open"
            | "close"
            | "separators"
            | "rowspan"
            | "columnspan"
            | "rowalign"
            | "columnalign"
            | "rowspacing"
            | "columnspacing"
            | "rowlines"
            | "columnlines"
            | "frame"
            | "framespacing"
            | "align"
            | "columnwidth"
            | "equalrows"
            | "equalcolumns"
            | "position"
            | "shift"
            | "stackalign"
            | "crossout"
            | "location"
            | "length"
            | "lquote"
            | "rquote"
    )
}
