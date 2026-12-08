//! A page read for how it looks ([`StyledPage`]).

use std::fmt;

use ego_tree::NodeRef;
use scraper::{Html, Node};

use crate::Options;
use crate::caller::{Chosen, Element, LeaveOut, Stop, Stopped};
use crate::cascade::Look;
use crate::parsed::ParsedPage;
use crate::read::{IdSet, Reading};

/// A page as it looks: its parse, how each element of it looks, and which elements it shows.
///
/// # Examples
///
/// ```
/// use doc_markdown::{KeepAll, Options, ParseOptions, ParsedPage, StyledPage};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/").unwrap();
/// let html = "<style>:root { --ink: #336699 } p { color: var(--ink) }</style>\
///             <p>Words.</p><p hidden>Gone.</p>";
/// let looks = ParseOptions { looks: true, ..ParseOptions::default() };
/// let page = ParsedPage::parse(html, Some(&url), &looks)?;
/// let styled = StyledPage::read(&page, &Options::default(), &mut KeepAll)?;
/// let texts: Vec<_> = styled
///     .texts()
///     .map(|(element, text)| (text, styled.look(element).and_then(|look| look.color())))
///     .collect();
/// assert_eq!(texts.len(), 1);
/// assert_eq!(texts[0].0, "Words.");
/// assert_eq!(texts[0].1.map(|colour| colour.hex()), Some("#336699".to_string()));
/// # Ok::<(), doc_markdown::Stopped>(())
/// ```
pub struct StyledPage<'p> {
    page: &'p ParsedPage,
    shown: IdSet,
}

impl fmt::Debug for StyledPage<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StyledPage")
            .field("shown", &self.shown.len())
            .finish_non_exhaustive()
    }
}

impl<'p> StyledPage<'p> {
    /// The page read for how it looks.
    ///
    /// # Errors
    /// [`Stopped`] when the caller stopped the reading before it ended ([`Options::stop`]).
    pub fn read(
        page: &'p ParsedPage,
        options: &Options<'_>,
        caller: &mut dyn LeaveOut,
    ) -> Result<Self, Stopped> {
        let stop = Stop::new(options.stop);
        let none = Chosen::default();
        let selectors = options.leave_out.unwrap_or(&none);
        stop.now()?;
        let shown = Reading::read(page, caller, selectors, &stop)?.shown_elements();
        Ok(Self { page, shown })
    }

    /// The page it reads.
    pub fn page(&self) -> &'p ParsedPage {
        self.page
    }

    /// The page as parsed ([`ParsedPage::html`]).
    pub fn html(&self) -> &'p Html {
        &self.page.html
    }

    /// Whether the page shows the element.
    pub fn shows(&self, element: Element<'_>) -> bool {
        self.shown.contains(&element.node().id())
    }

    /// How the element looks; none for one that is no part of the page, or where the page was
    /// parsed without its looks.
    pub fn look(&self, element: Element<'_>) -> Option<&'p Look> {
        self.page.cascade.look(element.node().id())
    }

    /// The texts the page draws, in its order, each with the element it is written in.
    pub fn texts(&self) -> impl Iterator<Item = (Element<'p>, &'p str)> + '_ {
        self.page.html.tree.root().descendants().filter_map(|node| {
            let Node::Text(text) = node.value() else {
                return None;
            };
            let parent: NodeRef<'_, Node> = node.parent()?;
            (self.shown.contains(&parent.id()) && !self.page.cascade.words_hidden(parent.id()))
                .then(|| (Element::new(parent), &*text.text))
        })
    }
}
