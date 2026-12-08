//! What a page says of itself.

use scraper::{Html, Node};
use url::Url;

use super::elements::html_tag;
use crate::address::link_address;
use crate::text::{collapsed, is_blank};

/// The prefixes of Open Graph's properties.
const OPEN_GRAPH_PREFIXES: &[&str] = &[
    "og",
    "fb",
    "article",
    "book",
    "books",
    "business",
    "music",
    "place",
    "product",
    "profile",
    "restaurant",
    "video",
];

/// What a page says of itself in its head ([`crate::ParsedPage::head`]).
#[derive(Debug, Default)]
pub struct Head {
    /// Its `<title>`, white space collapsed.
    pub(crate) title: Option<String>,
    /// Its `<html lang>`.
    pub(crate) language: Option<String>,
    /// Its canonical address, absolute.
    pub(crate) canonical: Option<String>,
    /// Its meta tags, in page order.
    metas: Vec<Meta>,
}

/// Whose a meta tag is: a name is looked up in Open Graph's first, then in the others, then in
/// Twitter's.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Record {
    OpenGraph,
    Other,
    Twitter,
}

/// A meta tag: whose it is, its key and its value.
#[derive(Debug)]
struct Meta {
    record: Record,
    key: String,
    value: String,
}

impl Head {
    /// The head of a parsed page, its addresses made absolute against `base` (none: only those it
    /// writes whole).
    pub(crate) fn read(html: &Html, base: Option<&Url>) -> Self {
        let mut head = Head::default();
        let mut titled = false;
        for node in html.tree.root().descendants() {
            let Node::Element(element) = node.value() else {
                continue;
            };
            match html_tag(element) {
                "html" => {
                    head.language = element
                        .attr("lang")
                        .map(|lang| lang.trim_matches(is_blank))
                        .filter(|lang| !lang.is_empty())
                        .map(str::to_owned);
                }
                "title" if !titled => {
                    titled = true;
                    let text: String = node
                        .descendants()
                        .filter_map(|node| match node.value() {
                            Node::Text(text) => Some(&*text.text),
                            _ => None,
                        })
                        .collect();
                    head.title = Some(collapsed(&text)).filter(|title| !title.is_empty());
                }
                "meta" => head.metas.extend(meta_of(element)),
                "link" if head.canonical.is_none() => {
                    let canonical = element.attr("rel").is_some_and(|rel| {
                        rel.split_ascii_whitespace()
                            .any(|token| token.eq_ignore_ascii_case("canonical"))
                    });
                    if canonical {
                        head.canonical = element
                            .attr("href")
                            .and_then(|href| link_address(href, base))
                            .filter(|address| matches!(address.scheme(), "http" | "https"))
                            .map(String::from);
                    }
                }
                _ => {}
            }
        }
        head
    }

    /// Its first HTML `<title>`'s text, white space collapsed; none for none, or one that shows no
    /// words.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Its root's `lang`; none for none.
    pub fn language(&self) -> Option<&str> {
        self.language.as_deref()
    }

    /// Its canonical address, absolute: its first `<link rel="canonical">` that names a web
    /// address.
    pub fn canonical(&self) -> Option<&str> {
        self.canonical.as_deref()
    }

    /// The values of its Open Graph property `name`, in page order, empty ones among them.
    pub fn open_graph<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.values(Record::OpenGraph, name)
    }

    /// The values of its other meta tags keyed `name`, in page order, empty ones among them.
    pub fn meta<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.values(Record::Other, name)
    }

    /// The values of the tags of `record` keyed `name`, in page order.
    fn values<'a>(&'a self, record: Record, name: &'a str) -> impl Iterator<Item = &'a str> + 'a {
        self.metas
            .iter()
            .filter(move |meta| meta.record == record && meta.key == name)
            .map(|meta| meta.value.as_str())
    }

    /// The first value the page gives under one of `names`, each looked up in Open Graph's tags,
    /// then the others, then Twitter's.
    pub fn first(&self, names: &[&str]) -> Option<&str> {
        names.iter().find_map(|name| {
            [Record::OpenGraph, Record::Other, Record::Twitter]
                .into_iter()
                .find_map(|record| {
                    self.metas
                        .iter()
                        .find(|meta| meta.record == record && meta.key == *name)
                        .map(|meta| meta.value.as_str())
                        .filter(|value| !value.is_empty())
                })
        })
    }
}

/// A meta tag with a `content`, keyed by its `property`, else its `name`.
fn meta_of(element: &scraper::node::Element) -> Option<Meta> {
    let content = element.attr("content")?;
    let property = element.attr("property");
    let key = property
        .or_else(|| element.attr("name"))?
        .trim_matches(is_blank);
    if key.is_empty() {
        return None;
    }
    let lower = key.to_lowercase();
    let prefix = lower.split(':').next().unwrap_or("");
    let (record, key) = if lower.starts_with("twitter:") {
        (Record::Twitter, lower)
    } else if property.is_some() && OPEN_GRAPH_PREFIXES.contains(&prefix) {
        (Record::OpenGraph, key.to_owned())
    } else if property.is_none() {
        (Record::Other, lower)
    } else {
        (Record::Other, key.to_owned())
    };
    Some(Meta {
        record,
        key,
        value: content.trim_matches(is_blank).to_owned(),
    })
}
