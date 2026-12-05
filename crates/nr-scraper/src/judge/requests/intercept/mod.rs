//! What a live page's requests are to the interception seed.

mod adapt;

#[cfg(test)]
#[path = "../../../../tests/unit/judge/requests/intercept/mod.rs"]
mod tests;

use std::sync::Arc;

use nr_shared::site::site;
use url::Url;

use self::adapt::{Asked, Rules};
use super::Vendors;
use super::hashed;
use crate::judge::seed::Intercept;
use crate::judge::tree::CssEngine;

/// What a request is for, as the interception's rules tell requests apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    /// The page's own document: its main frame's.
    Document,
    /// A frame's document.
    Frame,
    /// A script.
    Script,
    /// A style sheet.
    Style,
    /// An image.
    Image,
    /// Audio, video, a text track.
    Media,
    /// A font.
    Font,
    /// A data request: XHR, fetch, an event stream.
    Data,
    /// A beacon or a report the page sends.
    Ping,
    /// Anything else.
    Other,
}

impl Destination {
    /// The type by the lists' names.
    fn listed_as(self) -> &'static str {
        match self {
            Self::Document => "main_frame",
            Self::Frame => "sub_frame",
            Self::Script => "script",
            Self::Style => "stylesheet",
            Self::Image => "image",
            Self::Media => "media",
            Self::Font => "font",
            Self::Data => "xhr",
            Self::Ping => "ping",
            Self::Other => "other",
        }
    }
}

/// What the interception says of one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listing {
    /// Nothing names it.
    Clear,
    /// An anti-bot vendor's.
    AntiBot,
    /// A `media` item names it: it brings media, whatever its type, and fails as media does.
    Media,
    /// A rule names it: one of the seed's own (`own_rule`), else a filter list's; `other_site`.
    Named {
        /// Whether the rule is one of the seed's own.
        own_rule: bool,
        /// Whether the request goes to another site than the document asking for it, or that
        /// document is not known.
        other_site: bool,
    },
}

impl Listing {
    /// Whether it may be the page's activity: nothing names it.
    pub fn is_clear(self) -> bool {
        self == Self::Clear
    }
}

/// The seed's interception as a set compiles it.
#[derive(Debug)]
pub(crate) struct InterceptSeed {
    own: Arc<Rules>,
    media: Arc<Rules>,
    leaving: Arc<[Leaving]>,
}

/// An item that says what a request it fails leaves standing on its page.
#[derive(Debug)]
struct Leaving {
    rule: Rules,
    leaves: String,
}

impl InterceptSeed {
    /// The seed's `items`, each `leaves` compiled by `css`.
    pub(crate) fn compile(items: &[Intercept], css: &dyn CssEngine) -> Result<Self, String> {
        let mut own = Vec::new();
        let mut media = Vec::new();
        let mut leaving = Vec::new();
        for item in items {
            let at = format!("interception.yaml: block item {:?}", item.id);
            let (field, rule, named) = match (&item.rule, &item.media) {
                (Some(rule), None) => ("rule", rule, &mut own),
                (None, Some(rule)) => ("media", rule, &mut media),
                _ => {
                    return Err(format!(
                        "{at}: an item has a `rule` or a `media`, one of them"
                    ));
                }
            };
            if let Some(problem) = Rules::problem(rule) {
                return Err(format!("{at}: {field} {rule:?}: {problem}"));
            }
            if item.why.trim().is_empty() {
                return Err(format!("{at}: a rule says `why` it is there"));
            }
            if let Some(leaves) = &item.leaves {
                css.compile(leaves)
                    .map_err(|problem| format!("{at}: leaves {leaves:?}: {problem}"))?;
                leaving.push(Leaving {
                    rule: Rules::compile(rule)
                        .map_err(|why| format!("{at}: {field} {rule:?}: {why}"))?,
                    leaves: leaves.clone(),
                });
            }
            named.push(rule.as_str());
        }
        let compiled = |rules: &[&str], what: &str| {
            if rules.is_empty() {
                Ok(Rules::empty())
            } else {
                Rules::compile(&rules.join("\n"))
                    .map_err(|why| format!("interception.yaml: the {what} rules: {why}"))
            }
        };
        Ok(Self {
            own: Arc::new(compiled(&own, "block")?),
            media: Arc::new(compiled(&media, "media")?),
            leaving: leaving.into(),
        })
    }
}

/// A list whose text does not compile: it blocks nothing until a copy of it that compiles comes.
pub use nr_shared::seed::fetched::Refused;

/// The block lists the worker downloaded, compiled from their text.
#[derive(Debug)]
pub struct BlockLists {
    /// The addresses whose text is compiled.
    compiled: Vec<String>,
    /// The lists that do not compile.
    refused: Vec<Refused>,
    rules: Arc<Rules>,
}

impl BlockLists {
    /// No list: nothing is blocked by a list.
    pub fn none() -> Self {
        Self {
            compiled: Vec::new(),
            refused: Vec::new(),
            rules: Arc::new(Rules::empty()),
        }
    }

    /// The lists `texts` hold, each by its address.
    pub fn compile(texts: &[(String, String)]) -> Self {
        let mut lists = Self::none();
        let mut rules = Rules::empty();
        for (address, text) in texts {
            match Rules::compile(text) {
                Ok(list) => {
                    rules = rules.with(list);
                    lists.compiled.push(address.clone());
                }
                Err(why) => lists.refused.push(Refused {
                    list: address.clone(),
                    why,
                }),
            }
        }
        lists.rules = Arc::new(rules);
        lists
    }

    /// The addresses of the lists compiled.
    pub fn compiled(&self) -> &[String] {
        &self.compiled
    }

    /// The lists that do not compile: each blocks nothing.
    pub fn refused(&self) -> &[Refused] {
        &self.refused
    }
}

/// Which of the interception's rules may name a request of a kind ([`Interception::may_name`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MayName {
    /// A rule that blocks: one of the seed's own, or a list's.
    pub rule: bool,
    /// A `media` item, which fails what it names whatever its kind.
    pub media: bool,
}

/// What the interception asks a request of.
#[derive(Debug, Clone)]
pub struct Interception {
    own: Arc<Rules>,
    media: Arc<Rules>,
    leaving: Arc<[Leaving]>,
    lists: Arc<Rules>,
    vendors: Arc<Vendors>,
}

/// The request to `url` of kind `to`, asked for by the document at `from`, as the rules match it.
fn asked<'a>(url: &'a Url, from: Option<&'a Url>, to: Destination) -> Option<Asked<'a>> {
    let host = url.host_str()?;
    let source_host = from.and_then(Url::host_str).unwrap_or("");
    Some(Asked {
        url: url.as_str(),
        host,
        source_host,
        kind: to.listed_as(),
        third_party: source_host.is_empty() || site(host) != site(source_host),
    })
}

impl Interception {
    pub(crate) fn new(seed: &InterceptSeed, lists: &BlockLists, vendors: Arc<Vendors>) -> Self {
        Self {
            own: seed.own.clone(),
            media: seed.media.clone(),
            leaving: seed.leaving.clone(),
            lists: lists.rules.clone(),
            vendors,
        }
    }

    /// Which rules may name a request of kind `to`.
    pub fn may_name(&self, to: Destination) -> MayName {
        let kind = to.listed_as();
        MayName {
            rule: self.own.may_block(kind) || self.lists.may_block(kind),
            media: self.media.may_block(kind),
        }
    }

    /// What the request to `url` of kind `to` is, asked for by the document at `from`.
    pub fn of(&self, url: &Url, from: Option<&Url>, to: Destination) -> Listing {
        if self.vendors.is_request(url) {
            return Listing::AntiBot;
        }
        let Some(asked) = asked(url, from, to) else {
            return Listing::Clear;
        };
        if self.media.matches(&asked) {
            return Listing::Media;
        }
        let other_site = asked.third_party;
        if self.own.matches(&asked) {
            return Listing::Named {
                own_rule: true,
                other_site,
            };
        }
        if self.lists.matches(&asked) {
            return Listing::Named {
                own_rule: false,
                other_site,
            };
        }
        Listing::Clear
    }

    /// What the items whose rule names the request to `url` of kind `to` say it leaves standing on
    /// its page (`leaves`).
    pub fn leaves(&self, url: &Url, from: Option<&Url>, to: Destination) -> Vec<String> {
        if self.leaving.is_empty() {
            return Vec::new();
        }
        let Some(asked) = asked(url, from, to) else {
            return Vec::new();
        };
        self.leaving
            .iter()
            .filter(|item| item.rule.matches(&asked))
            .map(|item| item.leaves.clone())
            .collect()
    }

    /// Whether a script's text (`body`) is or holds an anti-bot vendor's script, by what it says of
    /// itself (`vendors.yaml` `scripts`), whatever address the site served it from.
    pub fn is_vendor_script(&self, body: &[u8]) -> bool {
        self.vendors.is_script(body)
    }

    /// Whether a script's, style sheet's or font's address names its content.
    pub fn is_content_hashed(&self, url: &Url) -> bool {
        hashed::is_content_hashed(url)
    }
}
