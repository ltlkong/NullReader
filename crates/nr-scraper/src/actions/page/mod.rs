//! The adaptor the module acts through: the few operations on a live page it needs.

use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use tokio::sync::watch;
use tokio::time::Instant;

/// Why an operation did not happen.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PageError {
    /// What was asked does not fit the page.
    #[error("{0}")]
    Misfit(String),
    /// The page's document went away under it: the page went on to another document.
    #[error("the page went to another document under it: {0}")]
    Moved(String),
    /// The tool failed to carry it out.
    #[error("{0}")]
    Tool(String),
}

/// Where an element is drawn, in the viewport's CSS pixels: the middle of its box, and its size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    /// How far the box's middle is from the viewport's left edge.
    pub x: f64,
    /// How far the box's middle is from the viewport's top edge.
    pub y: f64,
    /// The box's width.
    pub width: f64,
    /// The box's height.
    pub height: f64,
}

/// A frame the browser drew of the page's view.
#[derive(Debug, Clone)]
pub struct ScreenFrame {
    /// A PNG image.
    pub png: Arc<[u8]>,
    /// The view's width in CSS pixels: the image's width over it is how many of its pixels a CSS
    /// pixel is.
    pub view_width: f64,
}

/// What the main frame's current document sent to its own site with data.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Posts {
    /// The main frame's documents committed since the page was opened: the current one's number.
    pub document: u64,
    /// The POSTs the document sent to its own site.
    pub sent: u64,
    /// Of them, those on their way.
    pub open: u64,
}

/// What is told as each act of a step's own actions on its page begins: each `click`, `type`,
/// `press`, `select` and `move`, and each screen a `scroll` turns the wheel down, turn after turn of
/// a loop. Nothing else is an act: not a `wait`, `wait_for`, `capture` or `judge`, nor what the
/// default walk, a program or a solver unit does. The engine lets the page's lists go one part
/// further at each ([`crate::judge::ListParts`]).
pub trait Acts: std::fmt::Debug + Send + Sync {
    /// An act begins.
    fn begin(&self);
}

/// A live page, as the module acts on it.
#[async_trait]
pub trait Page: Send + Sync {
    /// Type `text` into whatever has the focus, a key for each character.
    async fn type_text(&self, text: &str) -> Result<(), PageError>;

    /// Press and release the key named `key`.
    async fn press(&self, key: &str) -> Result<(), PageError>;

    /// Turn the wheel at `(x, y)` by `(dx, dy)` CSS pixels.
    async fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64) -> Result<(), PageError>;

    /// Where the pointer stands, in the viewport's CSS pixels: where the last pointer event the page
    /// was sent (a move, press, release or turn of the wheel) put it; none before the first.
    fn pointer(&self) -> Option<(f64, f64)>;

    /// Move the pointer to `(x, y)`, one event.
    async fn pointer_move(&self, x: f64, y: f64) -> Result<(), PageError>;

    /// Press the left button at `(x, y)` and keep it down.
    async fn pointer_down(&self, x: f64, y: f64) -> Result<(), PageError>;

    /// Release the left button at `(x, y)`.
    async fn pointer_up(&self, x: f64, y: f64) -> Result<(), PageError>;

    /// Where the first element `selector` matches that is drawn is, wherever the page draws it.
    async fn find(&self, selector: &str, until: Instant) -> Result<Area, PageError>;

    /// The page as the browser draws it from now on.
    async fn screencast(&self) -> Result<watch::Receiver<Option<ScreenFrame>>, PageError>;

    /// Return once an element matches `selector`, in whichever document the page shows, woken by
    /// the change of the document that brings it.
    async fn wait_for(&self, selector: &str, until: Instant) -> Result<(), PageError>;

    /// Choose the option whose value is `value` of the `<select>` `selector` matches, with the
    /// events a person's choice sends.
    async fn select_option(&self, selector: &str, value: &str) -> Result<(), PageError>;

    /// Load the main frame's document again; return at its commit.
    async fn reload(&mut self) -> Result<(), PageError>;

    /// Whether the page was loaded again ([`Page::reload`]) in its step.
    fn reloaded(&self) -> bool;

    /// Whether the reply the main frame's current document came with set cookies.
    async fn document_set_cookies(&self) -> Result<bool, PageError>;

    /// The POSTs the main frame's current document sent to its own site, told anew at each change.
    async fn posts(&self) -> Result<watch::Receiver<Posts>, PageError>;

    /// Navigate the main frame to `url`; return at its commit, by `until`.
    async fn visit(&mut self, url: &str, until: Instant) -> Result<(), PageError>;

    /// The value of `expression` in the isolated world of the main frame's current document, a
    /// returned promise awaited.
    async fn read(&self, expression: &str) -> Result<serde_json::Value, PageError>;

    /// The page's HTML as it stands now, read at once, in UTF-8, its frames read into it as the
    /// page's hand-over reads them.
    async fn snapshot(&self, most: usize, until: Instant) -> Result<Bytes, PageError>;
}
