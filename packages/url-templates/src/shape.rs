//! An address's shape, a template's text, and matching.

use std::borrow::Borrow;

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, percent_decode_str, percent_encode};
use url::Url;

use crate::template::Template;

/// An address as a template reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddressShape {
    /// Its path's segments, as written.
    pub segments: Vec<String>,
    /// Its query's parameter names, sorted, each once.
    pub names: Vec<String>,
}

impl AddressShape {
    /// The shape of `url`.
    pub fn of(url: &Url) -> Self {
        let path = url.path();
        let segments = path
            .strip_prefix('/')
            .unwrap_or(path)
            .split('/')
            .map(str::to_owned)
            .collect();
        let mut names: Vec<String> = url
            .query_pairs()
            .map(|(name, _)| name.into_owned())
            .collect();
        names.sort_unstable();
        names.dedup();
        Self { segments, names }
    }

    /// The shape as text: a template of it whose every segment is a wildcard (`/{a}/{b}?k={c}`).
    pub fn text(&self) -> String {
        text_of(&vec![None; self.segments.len()], &self.names)
    }
}

/// The text of a template of `segments` (`None`: a wildcard) and `names`.
pub fn text_of(segments: &[Option<String>], names: &[String]) -> String {
    let mut wildcards = 0;
    let mut wildcard = || {
        wildcards += 1;
        format!("{{{}}}", wildcard_name(wildcards - 1))
    };
    let path: Vec<String> = segments
        .iter()
        .map(|segment| match segment {
            Some(text) => encoded(&percent_decode_str(text).collect::<Vec<u8>>()),
            None => wildcard(),
        })
        .collect();
    let query: Vec<String> = names
        .iter()
        .map(|name| format!("{}={}", encoded(name.as_bytes()), wildcard()))
        .collect();
    if query.is_empty() {
        format!("/{}", path.join("/"))
    } else {
        format!("/{}?{}", path.join("/"), query.join("&"))
    }
}

/// The name of the wildcard at `at`, counted from 0.
fn wildcard_name(at: usize) -> String {
    let letter = char::from(b'a' + (at % 26) as u8);
    if at < 26 {
        letter.to_string()
    } else {
        format!("{}{letter}", wildcard_name(at / 26 - 1))
    }
}

/// What a URI component keeps unencoded: letters, digits and `-_.!~*'()`.
const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')');

/// `bytes` percent-encoded as a URI component.
fn encoded(bytes: &[u8]) -> String {
    percent_encode(bytes, COMPONENT).to_string()
}

/// Whether a template matches an address of `shape`.
fn matches(template: &Template, shape: &AddressShape) -> bool {
    template.segments.len() == shape.segments.len()
        && template.names == shape.names
        && template
            .segments
            .iter()
            .zip(&shape.segments)
            .all(|(segment, own)| segment.as_ref().is_none_or(|fixed| fixed == own))
}

/// Of `templates`, the one the address `url` matches, the most specific of several.
pub fn match_of<'a, T>(templates: impl IntoIterator<Item = &'a T>, url: &Url) -> Option<&'a T>
where
    T: Borrow<Template> + 'a,
{
    let shape = AddressShape::of(url);
    templates
        .into_iter()
        .filter(|held| matches((*held).borrow(), &shape))
        .map(|held| (held, held.borrow().text()))
        .min_by(|(one, one_text), (other, other_text)| {
            let (one, other) = ((*one).borrow(), (*other).borrow());
            other
                .fixed()
                .cmp(&one.fixed())
                .then_with(|| one_text.cmp(other_text))
        })
        .map(|(held, _)| held)
}
