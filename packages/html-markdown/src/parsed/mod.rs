//! A page parsed once ([`ParsedPage`]), shared by every reading.

use std::fmt;

use scraper::Html;
use url::Url;

use crate::address;
use crate::caller::{Element, Stop, Stopped};
use crate::cascade::Cascade;
use crate::read::{self, IdSet};

pub use crate::read::Head;

/// A page parsed once, with what its style says of it and what it shows.
pub struct ParsedPage {
    pub(crate) html: Html,
    /// Its address.
    pub(crate) url: Url,
    /// What its addresses are resolved against ([`address::base_of`]).
    pub(crate) base: Url,
    pub(crate) cascade: Cascade,
    /// The elements it shows, by its markup and its own style.
    pub(crate) shown: IdSet,
}

impl fmt::Debug for ParsedPage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParsedPage")
            .field("url", &self.url.as_str())
            .field("base", &self.base.as_str())
            .field("shown", &self.shown.len())
            .finish_non_exhaustive()
    }
}

/// How a page is parsed.
#[derive(Clone, Copy, Default)]
pub struct ParseOptions<'a> {
    /// Whether how each element looks is read with its style ([`crate::StyledPage::look`]).
    pub looks: bool,
    /// Whether to stop: asked between the parse's phases and now and then as it walks the page.
    pub stop: Option<&'a dyn Fn() -> bool>,
}

impl fmt::Debug for ParseOptions<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ParseOptions")
            .field("looks", &self.looks)
            .field("stop", &self.stop.is_some())
            .finish()
    }
}

impl ParsedPage {
    /// The page `text` (its HTML, as text) at `url` parsed, its style cascaded and what it shows
    /// read.
    ///
    /// # Errors
    /// [`Stopped`] when the caller stopped the parse before it ended ([`ParseOptions::stop`]).
    ///
    /// # Examples
    ///
    /// ```
    /// use html_markdown::{Element, ParseOptions, ParsedPage};
    /// use scraper::Selector;
    /// use url::Url;
    ///
    /// let url = Url::parse("https://example.com/").unwrap();
    /// let page = ParsedPage::parse(
    ///     "<style>.gone { display: none }</style><p>Shown.</p><p class=gone>Not.</p>",
    ///     &url,
    ///     &ParseOptions::default(),
    /// )?;
    /// let p = Selector::parse("p").unwrap();
    /// let shown: Vec<bool> = page
    ///     .html()
    ///     .select(&p)
    ///     .map(|element| page.shows(Element::from(element)))
    ///     .collect();
    /// assert_eq!(shown, [true, false]);
    /// # Ok::<(), html_markdown::Stopped>(())
    /// ```
    pub fn parse(text: &str, url: &Url, options: &ParseOptions<'_>) -> Result<Self, Stopped> {
        let stop = Stop::new(options.stop);
        stop.now()?;
        let mut html = Html::parse_document(text);
        stop.now()?;
        read::read_frames(&mut html);
        stop.now()?;
        let cascade = if options.looks {
            Cascade::with_looks(&html, &stop)?
        } else {
            Cascade::of(&html, &stop)?
        };
        read::draw_shadow_roots(&mut html.tree);
        stop.now()?;
        let shown = read::shown(&html, &cascade, &stop)?;
        let base = address::base_of(&html, url);
        Ok(Self {
            html,
            url: url.clone(),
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

    /// Its address.
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// What its addresses are resolved against.
    pub fn base(&self) -> &Url {
        &self.base
    }

    /// Whether the page shows the element, by its markup and its own style.
    pub fn shows(&self, element: Element<'_>) -> bool {
        self.shown.contains(&element.node().id())
    }

    /// What the page says of itself in its head ([`Head`]), its addresses made absolute against its
    /// base.
    pub fn head(&self) -> Head {
        Head::read(&self.html, &self.base)
    }
}
