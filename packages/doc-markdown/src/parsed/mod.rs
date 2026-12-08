//! A page parsed once ([`ParsedPage`]), shared by every reading.

use std::fmt;

use scraper::Html;
use url::Url;

use crate::address;
use crate::caller::{Element, Stop, Stopped};
use crate::cascade::{Cascade, Linked, LinkedSheet};
use crate::read::{self, IdSet};

pub use crate::read::Head;

/// A page parsed once, with what its style says of it and what it shows.
pub struct ParsedPage {
    pub(crate) html: Html,
    /// Its address; none for a page that has none (a file uploaded).
    pub(crate) url: Option<Url>,
    /// What its addresses are resolved against ([`address::base_of`]); none for a page with no
    /// address that names no base whole.
    pub(crate) base: Option<Url>,
    pub(crate) cascade: Cascade,
    /// The elements it shows, by its markup and its own style.
    pub(crate) shown: IdSet,
}

impl fmt::Debug for ParsedPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParsedPage")
            .field("url", &self.url.as_ref().map(Url::as_str))
            .field("base", &self.base.as_ref().map(Url::as_str))
            .field("shown", &self.shown.len())
            .finish_non_exhaustive()
    }
}

/// How a page is parsed.
#[derive(Clone, Copy, Default)]
pub struct ParseOptions<'a> {
    /// Whether how each element looks is read with its style ([`crate::StyledPage::look`]).
    pub looks: bool,
    /// The style sheets the page links to, by their addresses ([`crate::linked_sheets`]), read with
    /// its own style for how it looks alone, where `looks` says so: never for what it shows nor
    /// how it is laid out. A link to a sheet not given counts for nothing, and a sheet's
    /// `@import` is not read.
    pub sheets: &'a [LinkedSheet<'a>],
    /// Whether to stop: asked between the parse's phases and now and then as it walks the page.
    pub stop: Option<&'a dyn Fn() -> bool>,
}

impl fmt::Debug for ParseOptions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParseOptions")
            .field("looks", &self.looks)
            .field("sheets", &self.sheets.len())
            .field("stop", &self.stop.is_some())
            .finish()
    }
}

impl ParsedPage {
    /// The page `text` (its HTML, as text) at `url` (none for a page that has no address) parsed,
    /// its style cascaded and what it shows read.
    ///
    /// # Errors
    /// [`Stopped`] when the caller stopped the parse before it ended ([`ParseOptions::stop`]).
    ///
    /// # Examples
    ///
    /// ```
    /// use doc_markdown::{Element, ParseOptions, ParsedPage};
    /// use scraper::Selector;
    /// use url::Url;
    ///
    /// let url = Url::parse("https://example.com/").unwrap();
    /// let page = ParsedPage::parse(
    ///     "<style>.gone { display: none }</style><p>Shown.</p><p class=gone>Not.</p>",
    ///     Some(&url),
    ///     &ParseOptions::default(),
    /// )?;
    /// let p = Selector::parse("p").unwrap();
    /// let shown: Vec<bool> = page
    ///     .html()
    ///     .select(&p)
    ///     .map(|element| page.shows(Element::from(element)))
    ///     .collect();
    /// assert_eq!(shown, [true, false]);
    /// # Ok::<(), doc_markdown::Stopped>(())
    /// ```
    pub fn parse(
        text: &str,
        url: Option<&Url>,
        options: &ParseOptions<'_>,
    ) -> Result<Self, Stopped> {
        let stop = Stop::new(options.stop);
        stop.now()?;
        let mut html = Html::parse_document(text);
        stop.now()?;
        read::read_frames(&mut html);
        stop.now()?;
        let cascade = if options.looks {
            // The base the page's links resolve against, as its own reading of addresses finds it.
            let base = (!options.sheets.is_empty())
                .then(|| address::base_of(&html, url))
                .flatten();
            let linked = Linked {
                base: base.as_ref(),
                sheets: options.sheets,
            };
            Cascade::with_looks(&html, &linked, &stop)?
        } else {
            Cascade::of(&html, &stop)?
        };
        read::draw_shadow_roots(&mut html.tree);
        stop.now()?;
        let shown = read::shown(&html, &cascade, &stop)?;
        let base = address::base_of(&html, url);
        Ok(Self {
            html,
            url: url.cloned(),
            base,
            cascade,
            shown,
        })
    }

    /// The page as parsed, its frames read in ([`crate::read_frames`]), each declarative shadow
    /// root drawn as its host's content, to walk with the package's `scraper` (an element of it
    /// seen as an [`Element`] by `Element::from`).
    pub fn html(&self) -> &Html {
        &self.html
    }

    /// Its address; none for a page that has none.
    pub fn url(&self) -> Option<&Url> {
        self.url.as_ref()
    }

    /// What its addresses are resolved against: its first `<base href>` resolved against its
    /// address, else its address; with no address, a `<base href>` that writes an address whole,
    /// else none.
    pub fn base(&self) -> Option<&Url> {
        self.base.as_ref()
    }

    /// Whether the page shows the element, by its markup and its own style.
    pub fn shows(&self, element: Element<'_>) -> bool {
        self.shown.contains(&element.node().id())
    }

    /// What the page says of itself in its head ([`Head`]), its addresses made absolute against its
    /// base.
    pub fn head(&self) -> Head {
        Head::read(&self.html, self.base.as_ref())
    }
}
