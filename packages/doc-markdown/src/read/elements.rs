//! What HTML says of an element by its tag.

use ego_tree::NodeRef;
use scraper::Node;
use scraper::node::Element;

use super::frames::holds_frame;

/// How a browser's own sheet lays out an element.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Display {
    /// A block of its own: it starts a line and ends one.
    Block,
    /// A box within its line (a picture, a control, a player).
    InlineBox,
    /// Within its line, its words running with their neighbours'.
    Inline,
}

/// The tag an element has in HTML.
pub(crate) fn html_tag(element: &Element) -> &str {
    let namespace: &str = &element.name.ns;
    if namespace == HTML_NAMESPACE {
        element.name()
    } else {
        ""
    }
}

pub(super) fn is_navigation(element: &Element) -> bool {
    html_tag(element) == "nav" || element.attr("role") == Some("navigation")
}

const HTML_NAMESPACE: &str = "http://www.w3.org/1999/xhtml";

/// How a browser's own sheet lays out an element of `tag`.
pub(crate) fn default_display(tag: &str) -> Display {
    match tag {
        "html" | "body" | "address" | "blockquote" | "center" | "dialog" | "div" | "figure"
        | "figcaption" | "footer" | "form" | "header" | "hr" | "legend" | "listing" | "main"
        | "p" | "plaintext" | "pre" | "search" | "xmp" | "article" | "aside" | "h1" | "h2"
        | "h3" | "h4" | "h5" | "h6" | "hgroup" | "nav" | "section" | "dir" | "dd" | "dl" | "dt"
        | "menu" | "ol" | "ul" | "li" | "table" | "caption" | "colgroup" | "col" | "thead"
        | "tbody" | "tfoot" | "tr" | "td" | "th" | "fieldset" | "details" | "summary"
        | "optgroup" | "option" => Display::Block,
        "input" | "select" | "textarea" | "svg" | "iframe" | "object" | "embed" | "canvas"
        | "button" | "meter" | "progress" | "marquee" | "img" | "video" | "audio" => {
            Display::InlineBox
        }
        _ => Display::Inline,
    }
}

/// Whether HTML defines an element of `tag`.
pub(crate) fn is_defined_by_html(tag: &str) -> bool {
    default_display(tag) != Display::Inline
        || matches!(
            tag,
            "a" | "abbr"
                | "b"
                | "bdi"
                | "bdo"
                | "cite"
                | "code"
                | "data"
                | "del"
                | "dfn"
                | "em"
                | "font"
                | "i"
                | "ins"
                | "kbd"
                | "label"
                | "mark"
                | "q"
                | "s"
                | "samp"
                | "small"
                | "span"
                | "strong"
                | "sub"
                | "sup"
                | "time"
                | "u"
                | "var"
                | "wbr"
                | "br"
                | "source"
                | "head"
                | "title"
                | "link"
                | "meta"
                | "base"
                | "script"
                | "style"
                | "noscript"
                | "template"
                | "math"
                | "picture"
                | "map"
                | "area"
                | "track"
                | "param"
                | "datalist"
                | "ruby"
                | "rb"
                | "rt"
                | "rtc"
                | "rp"
                | "frameset"
                | "frame"
                | "noembed"
                | "noframes"
        )
}

const SVG_NAMESPACE: &str = "http://www.w3.org/2000/svg";

/// Whether an element never shows text of the page.
pub(crate) fn never_shown(element: &Element) -> bool {
    let namespace: &str = &element.name.ns;
    if namespace == HTML_NAMESPACE {
        never_shown_tag(element.name()) && !holds_frame(element)
    } else {
        namespace == SVG_NAMESPACE
    }
}

fn never_shown_tag(tag: &str) -> bool {
    matches!(
        tag,
        "head"
            | "title"
            | "link"
            | "meta"
            | "base"
            | "script"
            | "style"
            | "noscript"
            | "template"
            | "svg"
            | "iframe"
            | "object"
            | "embed"
            | "canvas"
    )
}

/// Whether the markup alone says an element of `tag` is not drawn.
pub(crate) fn hidden_by_markup(tag: &str, element: &Element) -> bool {
    if element
        .attr("hidden")
        .is_some_and(|hidden| !hidden.eq_ignore_ascii_case("until-found"))
    {
        return true;
    }
    match tag {
        "dialog" => element.attr("open").is_none(),
        "input"
            if element
                .attr("type")
                .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("hidden")) =>
        {
            true
        }
        _ => element.attr("popover").is_some(),
    }
}

/// Elements of lists: an item outside one is no level of its own.
pub(crate) fn is_list(tag: &str) -> bool {
    matches!(tag, "ul" | "ol" | "menu")
}

/// Controls: what a visitor presses or fills, by tag or by role.
pub(crate) fn is_control(tag: &str, role: Option<&str>) -> bool {
    matches!(
        tag,
        "input" | "select" | "textarea" | "button" | "summary" | "label"
    ) || role.is_some_and(|role| {
        matches!(
            role,
            "button"
                | "tab"
                | "menuitem"
                | "menuitemcheckbox"
                | "menuitemradio"
                | "switch"
                | "checkbox"
                | "radio"
                | "option"
                | "treeitem"
                | "slider"
                | "spinbutton"
                | "combobox"
                | "textbox"
                | "searchbox"
                | "scrollbar"
        )
    })
}

/// The text an element holds as written, shown or not, but what never shows text (scripts, styles).
pub(crate) fn written_text_up_to(element: NodeRef<'_, Node>, most: Option<usize>) -> String {
    let mut text = String::new();
    let mut characters = 0;
    let mut left = vec![element];
    while let Some(node) = left.pop() {
        if most.is_some_and(|most| characters > most) {
            break;
        }
        match node.value() {
            Node::Text(words) => {
                characters += words.text.chars().count();
                text.push_str(&words.text);
            }
            Node::Element(inner) if node == element || !never_shown(inner) => {
                left.extend(node.children().rev());
            }
            _ => {}
        }
    }
    text
}

/// The text an element holds as written, shown or not, but what never shows text (scripts, styles).
pub(crate) fn written_text(element: NodeRef<'_, Node>) -> String {
    written_text_up_to(element, None)
}
