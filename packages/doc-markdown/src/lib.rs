//! Markdown of what a document holds, written by one writer, the same shape whatever came: a page
//! parsed once ([`ParsedPage`]: its HTML and address, [`convert`]), a document's file (a PDF, an
//! office, `OpenDocument`, RTF, EPUB or CSV file, [`convert_document`]) and a JSON value
//! ([`convert_json`]). Every reader builds the one tree the writer writes; what a page's reading
//! needs alone (its style's cascade, its frames, the caller's leaving out) is the page's. What a
//! page shows is written back as HTML too ([`shown_html`]).
//!
//! ```
//! use doc_markdown::{KeepAll, Options, ParseOptions, ParsedPage, convert};
//! use url::Url;
//!
//! let url = Url::parse("https://example.com/docs/").unwrap();
//! let html = "<h1>Title</h1><p>See <a href=\"next\">next</a>.</p>";
//! let page = ParsedPage::parse(html, Some(&url), &ParseOptions::default())?;
//! let markdown = convert(&page, &Options::default(), &mut KeepAll);
//! assert_eq!(markdown, Ok("# Title\n\nSee [next](https://example.com/docs/next).".to_string()));
//! # Ok::<(), doc_markdown::Stopped>(())
//! ```

// The tests name this crate by its name, as the callers do.
#[cfg(test)]
extern crate self as doc_markdown;

pub mod address;
mod caller;
mod cascade;
mod clean;
mod document;
mod json;
mod markup;
mod parsed;
mod read;
mod styled;
mod text;
mod tree;
mod write;

/// A page converted and Markdown read back, for this crate's tests.
#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;
#[cfg(test)]
#[path = "../tests/unit/lib/mod.rs"]
mod tests;

use std::fmt;

use caller::Stop;
pub use caller::{
    Chosen, Element, ElementId, FrameLines, KeepAll, LeaveOut, Reason, Selector, SelectorError,
    SelectorSet, Stopped, Text,
};
pub use cascade::{Colour, LinkedSheet, Look, linked_sheets};
pub use document::{DocumentError, DocumentKind, Unread, convert_document};
pub use json::{JsonError, convert_json};
pub use markup::shown_html;
pub use parsed::{Head, ParseOptions, ParsedPage};
pub use read::{html_as_written, read_frames};
pub use styled::StyledPage;

/// How a page is converted.
///
/// # Examples
///
/// ```
/// use doc_markdown::{KeepAll, Links, Options, ParseOptions, ParsedPage, convert};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/docs/").unwrap();
/// let html = "<title>Docs</title><h1>Docs</h1><p>Read <a href=\"intro\">the intro</a>.</p>";
/// let page = ParsedPage::parse(html, Some(&url), &ParseOptions::default())?;
/// let options = Options {
///     links: Links::Reference,
///     glance: true,
///     ..Options::default()
/// };
/// let markdown = convert(&page, &options, &mut KeepAll)?;
/// assert_eq!(
///     markdown,
///     "---\ntitle: Docs\nurl: https://example.com/docs/\nwords: 4\n\
///      sections:\n  - Docs\nlinks: 1\n\n---\n\n# Docs\n\n\
///      Read [the intro][1].\n\n---\n\n[1]: https://example.com/docs/intro"
/// );
/// # Ok::<(), doc_markdown::Stopped>(())
/// ```
///
/// ```
/// use doc_markdown::{KeepAll, Options, ParseOptions, ParsedPage, SelectorSet, convert};
/// use url::Url;
///
/// // A filter list's selectors, compiled once.
/// let set = SelectorSet::new(&[".cookie-banner", "#newsletter"]);
/// let url = Url::parse("https://example.com/").unwrap();
/// let html = "<div class=\"cookie-banner\">We use cookies.</div><p>The article.</p>";
/// let page = ParsedPage::parse(html, Some(&url), &ParseOptions::default())?;
/// // The first is in force for this page.
/// let chosen = set.choose([0]);
/// let options = Options { leave_out: Some(&chosen), ..Options::default() };
/// assert_eq!(convert(&page, &options, &mut KeepAll)?, "The article.");
/// # Ok::<(), doc_markdown::Stopped>(())
/// ```
///
/// ```
/// use std::sync::atomic::{AtomicBool, Ordering};
///
/// use doc_markdown::{KeepAll, Options, ParseOptions, ParsedPage, Stopped, convert};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/").unwrap();
/// let page = ParsedPage::parse("<p>Words.</p>", Some(&url), &ParseOptions::default())?;
/// let cancelled = AtomicBool::new(true);
/// let stop = || cancelled.load(Ordering::Relaxed);
/// let options = Options { stop: Some(&stop), ..Options::default() };
/// assert_eq!(convert(&page, &options, &mut KeepAll), Err(Stopped));
/// # Ok::<(), doc_markdown::Stopped>(())
/// ```
#[derive(Clone, Copy, Default)]
pub struct Options<'a> {
    /// The CSS selectors whose elements are left out, as notices.
    pub leave_out: Option<&'a Chosen<'a>>,
    /// How links and images name their addresses.
    pub links: Links,
    /// Whether the Markdown opens with the page's glance.
    pub glance: bool,
    /// Whether to stop: asked between the conversion's phases and now and then as it walks the
    /// page.
    pub stop: Option<&'a dyn Fn() -> bool>,
}

impl fmt::Debug for Options<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Options")
            .field("leave_out", &self.leave_out)
            .field("links", &self.links)
            .field("glance", &self.glance)
            .field("stop", &self.stop.is_some())
            .finish()
    }
}

impl<'a> Options<'a> {
    /// How the page's Markdown is written.
    fn writing(&self) -> Writing<'a> {
        Writing {
            links: self.links,
            glance: self.glance,
            stop: self.stop,
        }
    }
}

/// How a document's file or a JSON value is written: what [`Options`] says of a page's writing.
///
/// # Examples
///
/// ```
/// use doc_markdown::{Links, Writing, convert_json};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/item.json").unwrap();
/// let json = r#"{"name": "Tea", "price": 4}"#;
/// let writing = Writing { links: Links::Reference, ..Writing::default() };
/// assert_eq!(convert_json(json, Some(&url), &writing)?, "- **name**: Tea\n- **price**: 4");
/// # Ok::<(), doc_markdown::JsonError>(())
/// ```
#[derive(Clone, Copy, Default)]
pub struct Writing<'a> {
    /// How links and images name their addresses.
    pub links: Links,
    /// Whether the Markdown opens with the glance: the document's address and what is counted of
    /// it.
    pub glance: bool,
    /// Whether to stop: asked before and after each phase and now and then as the writer walks.
    pub stop: Option<&'a dyn Fn() -> bool>,
}

impl fmt::Debug for Writing<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Writing")
            .field("links", &self.links)
            .field("glance", &self.glance)
            .field("stop", &self.stop.is_some())
            .finish()
    }
}

/// How links and images name their addresses.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Links {
    /// In place: `[words](address)`, `![alt](address)`.
    #[default]
    Inline,
    /// By reference: `[words][1]` in the text and each address listed once at the Markdown's end,
    /// after a rule (`---`), one `[1]: address` line each, numbered from 1 in the order the text
    /// first names it, the same address keeping its number.
    Reference,
}

/// The Markdown of what a page shows.
///
/// # Errors
/// [`Stopped`] when the caller stopped the conversion before it ended ([`Options::stop`]).
///
/// # Examples
///
/// ```
/// use doc_markdown::{Element, LeaveOut, Options, ParseOptions, ParsedPage, Reason, convert};
/// use url::Url;
///
/// struct NoNavigation;
///
/// impl LeaveOut for NoNavigation {
///     fn leave_out(&mut self, element: Element<'_>) -> Option<Reason> {
///         (element.tag() == "nav").then_some(Reason::Frame)
///     }
/// }
///
/// let url = Url::parse("https://example.com/").unwrap();
/// let html = "<nav><a href=\"/\">Home</a></nav><p>The article.</p>";
/// let page = ParsedPage::parse(html, Some(&url), &ParseOptions::default())?;
/// let markdown = convert(&page, &Options::default(), &mut NoNavigation)?;
/// assert_eq!(markdown, "The article.");
/// # Ok::<(), doc_markdown::Stopped>(())
/// ```
pub fn convert(
    page: &ParsedPage,
    options: &Options<'_>,
    caller: &mut dyn LeaveOut,
) -> Result<String, Stopped> {
    let stop = Stop::new(options.stop);
    let none = Chosen::default();
    let selectors = options.leave_out.unwrap_or(&none);
    stop.now()?;
    let mut reading = read::Reading::read(page, caller, selectors, &stop)?;
    let head = options.glance.then(|| page.head());
    stop.now()?;
    let tree = clean::clean(&mut reading, page.url(), &stop)?;
    let writing = options.writing();
    let written = write::write(&tree, &writing, &stop)?;
    let kept = match caller.frame_lines() {
        Some(frame) => {
            write::within_frame_lines(&written.markdown, &frame, caller.keep_trailing_links())
        }
        None => 0..written.markdown.len(),
    };
    let about = head.as_ref().map(write::About::of_head);
    Ok(written.finish(kept, about.as_ref().map(|about| (about, page.url()))))
}
