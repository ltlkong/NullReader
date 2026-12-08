//! The style sheets a page links to (`<link rel~=stylesheet>`): which they are, and their text read
//! for how the page looks alone.

use scraper::Html;
use scraper::node::Element;
use url::Url;

use super::sheets::{self, Sheet};
use super::{elements, media};
use crate::address;

/// A style sheet a page links to, as its caller read it: its address and its text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkedSheet<'a> {
    /// Its address, absolute, as the page's link names it resolved against the page's base
    /// ([`linked_sheets`]).
    pub url: &'a str,
    /// Its text.
    pub text: &'a str,
}

/// The addresses of the style sheets the page `text` at `url` (none for a page with no address)
/// links to: its `<link rel~=stylesheet>` elements but an `alternate` one, of CSS whose media hold,
/// each `http:` or `https:` address resolved against the page's base, its fragment dropped, in
/// the page's order, each once. What the cascade reads for how the page looks, by these addresses
/// ([`crate::ParseOptions::sheets`]).
///
/// # Examples
///
/// ```
/// use url::Url;
///
/// let url = Url::parse("https://example.com/shop/").unwrap();
/// let page = r#"<link rel="stylesheet" href="/a.css"><link rel="alternate stylesheet" href="b.css">
///     <link rel="preload stylesheet" href="c.css#x"><link rel=stylesheet media=print href=d.css>"#;
/// let sheets: Vec<String> = doc_markdown::linked_sheets(page, Some(&url))
///     .into_iter()
///     .map(String::from)
///     .collect();
/// assert_eq!(sheets, ["https://example.com/a.css", "https://example.com/shop/c.css"]);
/// ```
pub fn linked_sheets(text: &str, url: Option<&Url>) -> Vec<Url> {
    let html = Html::parse_document(text);
    let base = address::base_of(&html, url);
    let mut sheets: Vec<Url> = Vec::new();
    for (_, element) in elements(html.tree.root()) {
        if let Some(sheet) = linked_sheet(element, base.as_ref())
            && !sheets.contains(&sheet)
        {
            sheets.push(sheet);
        }
    }
    sheets
}

/// The address of the style sheet `element` links the page to, resolved against `base`: a
/// `<link rel~=stylesheet>` but an `alternate` one, of CSS whose media hold, to an `http:` or
/// `https:` address; none for any other element.
pub(super) fn linked_sheet(element: &Element, base: Option<&Url>) -> Option<Url> {
    if !element.name().eq_ignore_ascii_case("link") {
        return None;
    }
    let rel = element.attr("rel")?;
    let mut tokens = rel.split_ascii_whitespace();
    if !tokens.clone().any(|t| t.eq_ignore_ascii_case("stylesheet"))
        || tokens.any(|t| t.eq_ignore_ascii_case("alternate"))
    {
        return None;
    }
    let css = element
        .attr("type")
        .is_none_or(|kind| kind.trim().is_empty() || kind.trim().eq_ignore_ascii_case("text/css"));
    if !css || !media::shown(element.attr("media").unwrap_or("")) {
        return None;
    }
    let mut url = address::web_address(element.attr("href")?, base)?;
    url.set_fragment(None);
    Some(url)
}

/// The sheet `element` links the page to, read for how the page looks alone, when the caller gave
/// its text (`given`): its rules' looks, never what decides whether an element is shown or how it
/// is laid out ([`super::Said`]). None for an element that links no sheet, or one not given.
pub(super) fn read(
    element: &Element,
    base: Option<&Url>,
    given: &[LinkedSheet<'_>],
) -> Option<Sheet> {
    let url = linked_sheet(element, base)?;
    let given = given.iter().find(|sheet| sheet.url == url.as_str())?;
    let mut sheet = sheets::read(given.text, true);
    for rule in &mut sheet.rules {
        rule.declarations.clear();
    }
    sheet.rules.retain(|rule| !rule.looks.is_empty());
    sheet.linked = true;
    Some(sheet)
}
