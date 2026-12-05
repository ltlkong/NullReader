//! The search engines whose result pages a search reads, one small file each.

mod bing;
mod duckduckgo;

use std::collections::BTreeMap;

use nr_shared::model::{Selector, Selectors};

use super::apis::Hit;

/// The engine a search that names none reads.
pub(crate) const DEFAULT: &str = "bing";

/// Every engine, by name.
pub(crate) const ENGINES: [&Engine; 2] = [&bing::BING, &duckduckgo::DUCKDUCKGO];

/// A search engine whose result pages are read.
#[derive(Debug)]
pub(crate) struct Engine {
    /// The name a request's `engine` names it by.
    pub name: &'static str,
    /// How many results its first page holds at most.
    pub first_size: u32,
    /// How many results each page after the first holds at most.
    pub later_size: u32,
    /// The address of a query's first result page.
    first_url: fn(&str) -> String,
    /// The XPath expressions of what a page says of the page after it, by name, each giving a
    /// string.
    form: fn() -> Vec<(&'static str, String)>,
    /// The page after the one read.
    next: fn(&str, u32, &Form) -> Result<Next, String>,
    /// The three expressions of the result at a place on the page, from 1.
    place: fn(u32) -> Place,
    /// The address a result's link, as the page writes it, leads to.
    target: fn(&str) -> Option<String>,
}

/// What a page says of the page after it, by name.
pub(crate) type Form = BTreeMap<String, String>;

/// The result page after the one read: the offset of its first result, and its address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Next {
    pub offset: u32,
    pub url: String,
}

/// The XPath expressions of one result on a page, each giving a string.
pub(crate) struct Place {
    pub url: String,
    pub title: String,
    pub snippet: String,
}

/// The engine named `name`.
pub(crate) fn named(name: &str) -> Option<&'static Engine> {
    ENGINES.into_iter().find(|engine| engine.name == name)
}

impl Engine {
    /// The address of `query`'s first result page.
    pub(crate) fn first_url(&self, query: &str) -> String {
        (self.first_url)(query)
    }

    /// How many results the page whose first result is at `offset` holds at most.
    pub(crate) fn size_at(&self, offset: u32) -> u32 {
        if offset == 0 {
            self.first_size
        } else {
            self.later_size
        }
    }

    /// How many result pages hold `limit` results.
    pub(crate) fn pages_for(&self, limit: u32) -> u32 {
        1 + limit
            .saturating_sub(self.first_size)
            .div_ceil(self.later_size)
    }

    /// The places a page's selectors read: as many as its larger page holds.
    fn places(&self) -> u32 {
        self.first_size.max(self.later_size)
    }

    /// The page of `query` after the one at `offset`, whose form read `form`; why there is none.
    pub(crate) fn next(&self, query: &str, offset: u32, form: &Form) -> Result<Next, String> {
        (self.next)(query, offset + self.size_at(offset), form)
    }

    /// What a page's values (by name) say of the page after it.
    pub(crate) fn form(&self, values: &BTreeMap<String, Option<String>>) -> Form {
        (self.form)()
            .into_iter()
            .filter_map(|(name, _)| {
                let value = values.get(name)?.as_deref()?.trim();
                (!value.is_empty()).then(|| (name.to_owned(), value.to_owned()))
            })
            .collect()
    }

    /// The address a result's link `href` leads to.
    pub(crate) fn target(&self, href: &str) -> Option<String> {
        (self.target)(href)
    }

    /// The selectors a result page is asked with: three of each place, and those of its form.
    pub(crate) fn selectors(&self) -> Selectors {
        let xpath = |expression: String| Selector {
            css: None,
            xpath: Some(expression),
            attribute: None,
            html: false,
            all: false,
            capture: None,
        };
        (1..=self.places())
            .flat_map(|i| {
                let place = (self.place)(i);
                [
                    (format!("url_{i}"), xpath(place.url)),
                    (format!("title_{i}"), xpath(place.title)),
                    (format!("snippet_{i}"), xpath(place.snippet)),
                ]
            })
            .chain(
                (self.form)()
                    .into_iter()
                    .map(|(name, expression)| (name.to_owned(), xpath(expression))),
            )
            .collect()
    }

    /// The results a page's selectors read (`values`, by name), in the order of their places.
    pub(crate) fn hits(&self, values: &BTreeMap<String, Option<String>>) -> Vec<Hit> {
        let read = |name: String| {
            values
                .get(&name)
                .and_then(Option::as_deref)
                .unwrap_or_default()
                .trim()
                .to_owned()
        };
        (1..=self.places())
            .filter_map(|i| {
                let href = read(format!("url_{i}"));
                let url = (!href.is_empty()).then(|| self.target(&href)).flatten()?;
                Some(Hit {
                    url,
                    title: read(format!("title_{i}")),
                    snippet: read(format!("snippet_{i}")),
                })
            })
            .collect()
    }
}

/// `href` itself, when it is an absolute `http:` or `https:` address.
fn web(href: &str) -> Option<String> {
    let url = url::Url::parse(href).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.to_string())
}

/// The XPath test of an element whose `class` holds `name` as a whole word.
fn class(name: &str) -> String {
    format!("contains(concat(' ', normalize-space(@class), ' '), ' {name} ')")
}

#[cfg(test)]
#[path = "../../../../tests/unit/services/search/engines/mod.rs"]
mod tests;
