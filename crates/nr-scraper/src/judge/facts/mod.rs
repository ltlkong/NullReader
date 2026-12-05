//! The page facts a rule may test.

mod own;

use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

pub(crate) use self::own::cookie_names;
pub use self::own::{OWN_REQUESTS, OwnRequest};
use crate::judge::ready::Runs;

/// The head of the body that `source` holds, as read (UTF-8).
pub(super) const SOURCE_BYTES: usize = 32 << 10;
/// The head of the document whose texts and lists are collected, the content of its scripts and
/// style sheets and what a tag carries beyond its first KiB not counted.
pub(super) const WINDOW_BYTES: usize = 64 << 10;

/// What a fact is, which decides the tests it takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactKind {
    /// A count, only ever growing: `at_least`, `at_most`, `is: <n>`.
    Number,
    /// Only ever turning true: `is: true|false`.
    Flag,
    /// A text: `matches`.
    Text,
    /// Items in document order: `matches` (some item does), `has` (some item is exactly), and
    /// `at_least`, `at_most`, `is: <n>` on the count.
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fact {
    /// Characters of shown text in the body (UTF-16 units, as written), the white space around each
    /// text left out.
    ShownText,
    /// Characters of shown text in the page's main content, counted the same way, a drawing's
    /// (`svg`) left out.
    MainShownText,
    /// Characters of shown text outside the page's frame, counted the same way, a drawing's left
    /// out.
    UnframedShownText,
    /// Characters of text a page keeps for later, counted the same way.
    ParkedText,
    /// Characters of text the markup hides in the page's main content, counted the same way.
    MainHiddenText,
    /// Shown elements drawn without text in the page's main content, fields aside.
    MainDrawn,
    /// The most item names one list of its JSON-LD holds that its shown text does not hold.
    ListedUnshown,
    /// The fewest item names its shown text holds of one such list that has a name it does not
    /// hold.
    ListedShown,
    /// Scripts a browser runs: an address or code, of no type or a JavaScript one (`module` too).
    Scripts,
    /// Shown elements drawn without text.
    Drawn,
    /// Fields for a visitor to fill.
    Fields,
    /// Paragraphs (`p`) of 200 characters or more.
    ProseParagraphs,
    /// Forms.
    Forms,
    /// The most `data-` attributes one element carries whose values read as opaque ids, of the
    /// elements that may hold others, a script aside.
    MostDataKeys,
    /// Whether the page has an h1.
    HasH1,
    /// Whether it declares a product: an `itemtype` naming Product, or JSON-LD whose `@type` is
    /// `Product`.
    DeclaresProduct,
    /// Whether its JSON-LD declares a list of items (`lists.yaml`: `item-list-json-ld`).
    DeclaresItemList,
    /// Whether an inline JSON data script holds a list of ids.
    DataListsIds,
    /// The body's first 32 KiB, whatever its type, read by the charset its reply named as UTF-8.
    Source,
    /// The first title outside an svg (at most 512 characters).
    Title,
    /// The shown text, its texts joined by spaces (the first 2,048 characters).
    Text,
    /// The first shown text that is not empty (at most 256 characters).
    FirstText,
    /// The first three shown texts that are not empty.
    FirstTexts,
    /// The shown texts that are not empty (the first 64, at most 256 characters each).
    Texts,
    /// The shown headings, h1 to h6 (the first 32, 256 characters each).
    Headings,
    /// The title and the shown h1s: where a page says what it is.
    TopHeadings,
    /// Where an error page puts its heading.
    ErrorHeadings,
    /// Element ids, each once (the first 512, 128 characters each).
    Ids,
    /// The names of what a visitor is shown in the body.
    ShownNames,
    /// Form actions (the first 32, 512 characters each).
    FormActions,
    /// iframe and frame addresses (the first 32, 512 characters each).
    FrameSrcs,
    /// Script addresses (the first 64, 512 characters each).
    ScriptSrcs,
    /// The code of inline scripts a browser runs (the first 16, 8 KiB each).
    InlineScripts,
    /// The `content` of `<meta http-equiv="refresh">` (the first 8, 512 characters each).
    MetaRefreshes,
    /// What each top-level `noscript` says, anywhere in the document.
    Noscripts,

    // ---- measured of a live page (`Measurements`) ----
    /// The page's own data requests (to its site) the site refused and has not answered since.
    OwnDataRefused,
    /// Loaders the view shows that the walk brought back.
    LoadersBroughtBack,
    /// Where the documents of the page's frames stand, as the tool that runs it tells them.
    FrameUrls,
}

impl Fact {
    pub const ALL: [Fact; 38] = [
        Fact::ShownText,
        Fact::MainShownText,
        Fact::UnframedShownText,
        Fact::ParkedText,
        Fact::MainHiddenText,
        Fact::MainDrawn,
        Fact::ListedUnshown,
        Fact::ListedShown,
        Fact::Scripts,
        Fact::Drawn,
        Fact::Fields,
        Fact::ProseParagraphs,
        Fact::Forms,
        Fact::MostDataKeys,
        Fact::HasH1,
        Fact::DeclaresProduct,
        Fact::DeclaresItemList,
        Fact::DataListsIds,
        Fact::Source,
        Fact::Title,
        Fact::Text,
        Fact::FirstText,
        Fact::FirstTexts,
        Fact::Texts,
        Fact::Headings,
        Fact::TopHeadings,
        Fact::ErrorHeadings,
        Fact::Ids,
        Fact::ShownNames,
        Fact::FormActions,
        Fact::FrameSrcs,
        Fact::ScriptSrcs,
        Fact::InlineScripts,
        Fact::MetaRefreshes,
        Fact::Noscripts,
        Fact::OwnDataRefused,
        Fact::LoadersBroughtBack,
        Fact::FrameUrls,
    ];

    pub fn kind(self) -> FactKind {
        match self {
            Fact::ShownText
            | Fact::MainShownText
            | Fact::UnframedShownText
            | Fact::ParkedText
            | Fact::MainHiddenText
            | Fact::MainDrawn
            | Fact::ListedUnshown
            | Fact::ListedShown
            | Fact::Scripts
            | Fact::Drawn
            | Fact::Fields
            | Fact::ProseParagraphs
            | Fact::Forms
            | Fact::MostDataKeys
            | Fact::OwnDataRefused
            | Fact::LoadersBroughtBack => FactKind::Number,
            Fact::HasH1 | Fact::DeclaresProduct | Fact::DeclaresItemList | Fact::DataListsIds => {
                FactKind::Flag
            }
            Fact::Source | Fact::Title | Fact::Text | Fact::FirstText => FactKind::Text,
            Fact::FirstTexts
            | Fact::Texts
            | Fact::Headings
            | Fact::TopHeadings
            | Fact::ErrorHeadings
            | Fact::Ids
            | Fact::ShownNames
            | Fact::FormActions
            | Fact::FrameSrcs
            | Fact::ScriptSrcs
            | Fact::InlineScripts
            | Fact::MetaRefreshes
            | Fact::Noscripts
            | Fact::FrameUrls => FactKind::List,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Fact::ShownText => "shown_text",
            Fact::MainShownText => "main_shown_text",
            Fact::UnframedShownText => "unframed_shown_text",
            Fact::ParkedText => "parked_text",
            Fact::MainHiddenText => "main_hidden_text",
            Fact::MainDrawn => "main_drawn",
            Fact::ListedUnshown => "listed_unshown",
            Fact::ListedShown => "listed_shown",
            Fact::Scripts => "scripts",
            Fact::Drawn => "drawn",
            Fact::Fields => "fields",
            Fact::ProseParagraphs => "prose_paragraphs",
            Fact::Forms => "forms",
            Fact::MostDataKeys => "most_data_keys",
            Fact::HasH1 => "has_h1",
            Fact::DeclaresProduct => "declares_product",
            Fact::DeclaresItemList => "declares_item_list",
            Fact::DataListsIds => "data_lists_ids",
            Fact::Source => "source",
            Fact::Title => "title",
            Fact::Text => "text",
            Fact::FirstText => "first_text",
            Fact::FirstTexts => "first_texts",
            Fact::Texts => "texts",
            Fact::Headings => "headings",
            Fact::TopHeadings => "top_headings",
            Fact::ErrorHeadings => "error_headings",
            Fact::Ids => "ids",
            Fact::ShownNames => "shown_names",
            Fact::FormActions => "form_actions",
            Fact::FrameSrcs => "frame_srcs",
            Fact::ScriptSrcs => "script_srcs",
            Fact::InlineScripts => "inline_scripts",
            Fact::MetaRefreshes => "meta_refreshes",
            Fact::Noscripts => "noscripts",
            Fact::OwnDataRefused => "own_data_refused",
            Fact::LoadersBroughtBack => "loaders_brought_back",
            Fact::FrameUrls => "frame_urls",
        }
    }

    /// Measured of a live page ([`Measurements`]), not read from its document.
    pub fn is_measured(self) -> bool {
        matches!(
            self,
            Fact::OwnDataRefused | Fact::LoadersBroughtBack | Fact::FrameUrls
        )
    }
}

/// The value of a measured fact: a count, or a list's items, bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Measured<'a> {
    Number(u64),
    List(&'a [String]),
}

/// What a scraper that runs a page measured of it at one moment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Measurements {
    /// The tool that runs the page: a browser, or a renderer (the rules' `runs`).
    pub runs: Option<Runs>,
    /// How long its document took to come, ms.
    pub document_ms: Option<u64>,
    /// Documents its main frame committed in the step so far.
    pub documents: u64,
    /// Its main frame's document is parsed.
    pub document_loaded: bool,
    /// Its main frame is on its way to another document.
    pub navigating: bool,
    /// The requests of its activity on their way.
    pub requests_open: u64,
    /// Of those open, the scripts of the document's own host.
    pub own_scripts_open: u64,
    /// Of those open, the data requests to the page's own site.
    pub own_data_open: u64,
    /// How long ago the newest request of its activity open was sent, ms; `None`: none is open.
    pub newest_request_ms: Option<u64>,
    /// Its own data requests the site refused and has not served since.
    pub own_data_refused: u64,
    /// A list's next parts held on the document.
    pub parts_held: u64,
    /// How long ago a request of its activity last ended on the document, ms.
    pub since_activity_ended_ms: Option<u64>,
    /// The probe, answering on the document, has not read the page since a request of its activity
    /// last ended, or since the walk brought the loaders in its view back.
    pub unread: Option<bool>,
    /// What the probe read of the page at its last reading; `None`: it was not read yet.
    pub reading: Option<Probed>,
    /// Where the documents of its frames stand, as its tool told them, in the order its frames came
    /// ([`Fact::FrameUrls`]).
    pub frames: Frames,
}

/// Where the documents of a live page's frames stand ([`Fact::FrameUrls`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frames(Arc<[String]>);

impl Frames {
    /// The frames at `urls`, in the order they came, bounded.
    pub fn of<'a>(urls: impl IntoIterator<Item = &'a str>) -> Self {
        Self(
            urls.into_iter()
                .take(bounds::ADDRESSES)
                .map(|url| head(url, bounds::ADDRESS_CHARS).to_string())
                .collect(),
        )
    }

    /// Their addresses.
    pub fn urls(&self) -> &[String] {
        &self.0
    }
}

impl Default for Frames {
    fn default() -> Self {
        Self::of([])
    }
}

impl Serialize for Frames {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter())
    }
}

impl<'de> Deserialize<'de> for Frames {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let urls = Vec::<String>::deserialize(deserializer)?;
        Ok(Self::of(urls.iter().map(String::as_str)))
    }
}

/// What the probe read of a live page at one reading, as of the moment it was measured.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Probed {
    /// Its main thread has worked without an idle moment since its last idle one.
    pub unidled_work: bool,
    /// How long its main thread has worked without an idle moment, ms; 0 when it is idle.
    pub busy_ms: u64,
    /// How long ago its main thread last worked, ms; `None`: it has not worked yet.
    pub since_work_ms: Option<u64>,
    /// Pieces of content this reading found that the one before did not.
    pub new_content: u64,
    /// Characters of text the page shows, counted up to the probe's bound (`probe.yaml`'s
    /// `shown_counted`).
    pub shown_characters: u64,
    /// Of those, the characters outside the page's frame: its content, counted up to the same
    /// bound.
    pub content_characters: u64,
    /// Its loaders, as its tool can tell them.
    pub loaders: Loaders,
    /// Its DOM changed between the probe's last two readings.
    pub dom_growing: Option<bool>,
}

/// A live page's loaders, as its tool declares it can tell them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Loaders {
    /// A page its tool lays out: the loaders the view shows that the walk brought back.
    BroughtBack(u64),
    /// A page its tool does not lay out: the loaders its style shows, wherever they are.
    Shown(u64),
}

impl Measurements {
    /// A measured fact's value; `None` for one this page has no value of, or a fact read from the
    /// document.
    pub fn value(&self, fact: Fact) -> Option<Measured<'_>> {
        match fact {
            Fact::FrameUrls => Some(Measured::List(self.frames.urls())),
            Fact::OwnDataRefused => Some(Measured::Number(self.own_data_refused)),
            Fact::LoadersBroughtBack => match self.reading.as_ref()?.loaders {
                Loaders::BroughtBack(n) => Some(Measured::Number(n)),
                Loaders::Shown(_) => None,
            },
            _ => None,
        }
    }
}

/// `text`'s first `chars` characters.
fn head(text: &str, chars: usize) -> &str {
    text.char_indices()
        .nth(chars)
        .map_or(text, |(at, _)| &text[..at])
}

/// The bounds of the collected texts and lists, in characters and items.
pub(super) mod bounds {
    pub(crate) const TITLE_CHARS: usize = 512;
    pub(crate) const TEXT_CHARS: usize = 2048;
    pub(crate) const ITEM_CHARS: usize = 256;
    pub(crate) const FIRST_TEXTS: usize = 3;
    pub(crate) const TEXTS: usize = 64;
    pub(crate) const HEADINGS: usize = 32;
    pub(crate) const NAMES: usize = 512;
    pub(crate) const NAME_CHARS: usize = 128;
    pub(crate) const ADDRESSES: usize = 32;
    pub(crate) const SCRIPT_ADDRESSES: usize = 64;
    pub(crate) const ADDRESS_CHARS: usize = 512;
    pub(crate) const INLINE_SCRIPTS: usize = 16;
    pub(crate) const INLINE_SCRIPT_BYTES: usize = 8 << 10;
    pub(crate) const META_REFRESHES: usize = 8;
    pub(crate) const NOSCRIPTS: usize = 8;
    pub(crate) const NOSCRIPT_BYTES: usize = 2 << 10;
}
