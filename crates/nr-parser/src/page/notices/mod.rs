//! Notice lists: filter lists whose element-hiding rules identify a page's notices
//! ([`PageNotices`]).

mod adapt;

#[cfg(test)]
#[path = "../../../tests/unit/page/notices/mod.rs"]
mod tests;

use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

use html_markdown::{Chosen, SelectorSet};
use url::Url;

use self::adapt::{Hiding, PageHiding};
/// A list whose text does not compile: it tells no notice until a copy of it that compiles comes.
pub use nr_shared::seed::fetched::Refused;

/// The notice lists, compiled from the text the worker downloaded.
#[derive(Debug)]
pub struct NoticeLists {
    /// The addresses whose text is compiled.
    compiled: Vec<String>,
    /// The lists that do not compile.
    refused: Vec<Refused>,
    hiding: Arc<Hiding>,
    selectors: Arc<Selectors>,
    /// The hiding rules that tell nothing.
    unread: usize,
}

/// Every plain CSS selector the lists' element-hiding rules and exceptions name, compiled once per
/// write of the lists.
#[derive(Default)]
struct Selectors {
    set: SelectorSet,
    /// Each selector's place in the set, by its text.
    places: HashMap<String, usize>,
}

impl fmt::Debug for Selectors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Selectors")
            .field("set", &self.set)
            .finish_non_exhaustive()
    }
}

impl Selectors {
    /// The selectors `css` names, each text once, compiled.
    fn compile<'a>(css: impl IntoIterator<Item = &'a str>) -> Self {
        let mut places = HashMap::new();
        let mut texts = Vec::new();
        for text in css {
            if !places.contains_key(text) {
                places.insert(text.to_string(), texts.len());
                texts.push(text);
            }
        }
        Self {
            set: SelectorSet::new(&texts),
            places,
        }
    }

    /// Whether the selector `css` compiled: one that did not tells nothing.
    fn compiled(&self, css: &str) -> bool {
        self.places
            .get(css)
            .is_some_and(|&place| self.set.compiled(place))
    }
}

impl NoticeLists {
    /// No list: no notice is told by a list.
    pub fn none() -> Self {
        Self {
            compiled: Vec::new(),
            refused: Vec::new(),
            hiding: Arc::new(Hiding::empty()),
            selectors: Arc::new(Selectors::default()),
            unread: 0,
        }
    }

    /// The lists `texts` hold, each by its address.
    pub fn compile(texts: &[(String, String)]) -> Self {
        let mut lists = Self::none();
        let mut hiding = Hiding::empty();
        let mut rules = Vec::new();
        for (address, text) in texts {
            match Hiding::compile(text) {
                Ok((list, read)) => {
                    hiding = hiding.with(list);
                    rules.extend(read);
                    lists.compiled.push(address.clone());
                }
                Err(why) => lists.refused.push(Refused {
                    list: address.clone(),
                    why,
                }),
            }
        }
        let selectors = Selectors::compile(rules.iter().filter_map(|rule| rule.css.as_deref()));
        lists.unread = rules
            .iter()
            .filter(|rule| {
                rule.hides
                    && !rule
                        .css
                        .as_deref()
                        .is_some_and(|css| selectors.compiled(css))
            })
            .count();
        lists.hiding = Arc::new(hiding);
        lists.selectors = Arc::new(selectors);
        lists
    }

    /// The addresses of the lists compiled.
    pub fn compiled(&self) -> &[String] {
        &self.compiled
    }

    /// The lists that do not compile: each tells no notice.
    pub fn refused(&self) -> &[Refused] {
        &self.refused
    }

    /// How many of the lists' hiding rules tell nothing: no CSS selector, or none the parsers read.
    pub fn unread(&self) -> usize {
        self.unread
    }

    /// What the lists tell of the notices of the page at `url`.
    pub fn page(&self, url: &Url) -> PageNotices {
        let (selectors, page) = self.hiding.page(url.as_str());
        let places = selectors
            .iter()
            .filter_map(|css| {
                let place = self.selectors.places.get(css.as_str()).copied();
                if place.is_none() {
                    tracing::error!(
                        selector = %css,
                        "notice lists: a page is given a selector that is none of their rules': it tells no notice"
                    );
                }
                place
            })
            .collect();
        PageNotices {
            page,
            hiding: self.hiding.clone(),
            selectors: self.selectors.clone(),
            places,
        }
    }
}

/// What the notice lists tell of one page's notices.
#[derive(Debug)]
pub struct PageNotices {
    hiding: Arc<Hiding>,
    page: PageHiding,
    selectors: Arc<Selectors>,
    /// The places of the page's selectors in the lists' set.
    places: Vec<usize>,
}

impl PageNotices {
    /// The selectors of the page's notices the lists name for every page and for its host, chosen
    /// of those compiled once with the lists.
    pub fn selectors(&self) -> Chosen<'_> {
        self.selectors.set.choose(self.places.iter().copied())
    }

    /// The places, in the lists' set compiled once, of the selectors of the notices the lists name
    /// by an element's classes and id, each that compiled.
    pub fn named_by<'a>(
        &self,
        classes: impl IntoIterator<Item = &'a str>,
        id: Option<&'a str>,
    ) -> Vec<usize> {
        self.hiding
            .named_by(&self.page, classes, id)
            .iter()
            .filter_map(|css| {
                let place = self.selectors.places.get(css.as_str()).copied();
                if place.is_none() {
                    tracing::error!(
                        selector = %css,
                        "notice lists: an element names a selector that is none of their rules': it tells no notice"
                    );
                }
                place
            })
            // One that is no CSS the package reads tells nothing: it was counted when the lists
            // were compiled.
            .filter(|&place| self.selectors.set.compiled(place))
            .collect()
    }

    /// The selectors at `places` in the lists' set ([`PageNotices::named_by`]) chosen into `chosen`
    /// too.
    pub fn choose_into<'s>(&'s self, chosen: &mut Chosen<'s>, places: &[usize]) {
        chosen.add(&self.selectors.set, places.iter().copied());
    }
}
