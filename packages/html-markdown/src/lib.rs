//! HTML to Markdown: one call turns a page parsed once ([`ParsedPage`]: its
//! HTML and address) into the Markdown of what the page shows.
//!
//! ```
//! use html_markdown::{KeepAll, Options, ParseOptions, ParsedPage, convert};
//! use url::Url;
//!
//! let url = Url::parse("https://example.com/docs/").unwrap();
//! let html = "<h1>Title</h1><p>See <a href=\"next\">next</a>.</p>";
//! let page = ParsedPage::parse(html, &url, &ParseOptions::default())?;
//! let markdown = convert(&page, &Options::default(), &mut KeepAll);
//! assert_eq!(markdown, Ok("# Title\n\nSee [next](https://example.com/docs/next).".to_string()));
//! # Ok::<(), html_markdown::Stopped>(())
//! ```

// The tests name this crate by its name, as the callers do.
#[cfg(test)]
extern crate self as html_markdown;

pub mod address;
mod caller;
mod cascade;
mod clean;
mod parsed;
mod read;
mod styled;
mod text;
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
pub use cascade::{Colour, Look};
pub use parsed::{Head, ParseOptions, ParsedPage};
pub use read::{html_as_written, read_frames};
pub use styled::StyledPage;

/// How a page is converted.
///
/// # Examples
///
/// ```
/// use html_markdown::{KeepAll, Links, Options, ParseOptions, ParsedPage, convert};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/docs/").unwrap();
/// let html = "<title>Docs</title><h1>Docs</h1><p>Read <a href=\"intro\">the intro</a>.</p>";
/// let page = ParsedPage::parse(html, &url, &ParseOptions::default())?;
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
/// # Ok::<(), html_markdown::Stopped>(())
/// ```
///
/// ```
/// use html_markdown::{KeepAll, Options, ParseOptions, ParsedPage, SelectorSet, convert};
/// use url::Url;
///
/// // A filter list's selectors, compiled once.
/// let set = SelectorSet::new(&[".cookie-banner", "#newsletter"]);
/// let url = Url::parse("https://example.com/").unwrap();
/// let html = "<div class=\"cookie-banner\">We use cookies.</div><p>The article.</p>";
/// let page = ParsedPage::parse(html, &url, &ParseOptions::default())?;
/// // The first is in force for this page.
/// let chosen = set.choose([0]);
/// let options = Options { leave_out: Some(&chosen), ..Options::default() };
/// assert_eq!(convert(&page, &options, &mut KeepAll)?, "The article.");
/// # Ok::<(), html_markdown::Stopped>(())
/// ```
///
/// ```
/// use std::sync::atomic::{AtomicBool, Ordering};
///
/// use html_markdown::{KeepAll, Options, ParseOptions, ParsedPage, Stopped, convert};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/").unwrap();
/// let page = ParsedPage::parse("<p>Words.</p>", &url, &ParseOptions::default())?;
/// let cancelled = AtomicBool::new(true);
/// let stop = || cancelled.load(Ordering::Relaxed);
/// let options = Options { stop: Some(&stop), ..Options::default() };
/// assert_eq!(convert(&page, &options, &mut KeepAll), Err(Stopped));
/// # Ok::<(), html_markdown::Stopped>(())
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
/// use html_markdown::{Element, LeaveOut, Options, ParseOptions, ParsedPage, Reason, convert};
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
/// let page = ParsedPage::parse(html, &url, &ParseOptions::default())?;
/// let markdown = convert(&page, &Options::default(), &mut NoNavigation)?;
/// assert_eq!(markdown, "The article.");
/// # Ok::<(), html_markdown::Stopped>(())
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
    let tree = clean::clean(&mut reading, &page.url, &stop)?;
    let written = write::write(&tree, options.links, options.glance, &stop)?;
    let kept = match caller.frame_lines() {
        Some(frame) => write::within_frame_lines(&written.markdown, &frame),
        None => 0..written.markdown.len(),
    };
    Ok(written.finish(kept, head.as_ref().map(|head| (head, &page.url))))
}
