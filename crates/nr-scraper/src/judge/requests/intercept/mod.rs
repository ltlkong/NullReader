//! What a live page's requests are to the interception seed.

mod adapt;

#[cfg(test)]
#[path = "../../../../tests/unit/judge/requests/intercept/mod.rs"]
mod tests;

use std::sync::Arc;

use bytes::Bytes;
use futures::future::BoxFuture;
use nr_shared::site::site;
use url::Url;

use self::adapt::{Asked, Rules, listed};
use super::hashed;
use super::scripts::PageScripts;
use super::sites::OwnSites;
use super::{ReadBody, RequestKind, Vendors};
use crate::judge::seed::InterceptionSeed;
use crate::judge::tree::CssEngine;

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
    /// What a document's own site is.
    own_sites: OwnSites,
}

/// An item that says what a request it fails leaves standing on its page.
#[derive(Debug)]
struct Leaving {
    rule: Rules,
    leaves: String,
}

impl InterceptSeed {
    /// What a document's own site is, by the seed.
    pub(crate) fn own_sites(&self) -> OwnSites {
        self.own_sites.clone()
    }

    /// The seed's items, each `leaves` compiled by `css`, and what a document's own site is.
    pub(crate) fn compile(seed: &InterceptionSeed, css: &dyn CssEngine) -> Result<Self, String> {
        let own_sites = OwnSites::compile(seed)?;
        let items = &seed.block;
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
            own_sites,
        })
    }
}

/// One block list's text compiled ([`nr_shared::seed::fetched::FetchedKind`]).
#[derive(Debug)]
pub struct BlockList(Rules);

impl BlockList {
    /// The request rules of a list's `text`.
    ///
    /// # Errors
    /// Why the text does not compile.
    pub fn compile(text: &str) -> Result<Self, String> {
        Rules::compile(text).map(Self)
    }
}

/// The block lists the worker downloaded, those that compiled made one.
#[derive(Debug)]
pub struct BlockLists {
    rules: Arc<Rules>,
}

impl BlockLists {
    /// No list: nothing is blocked by a list.
    pub fn none() -> Self {
        Self::of(Vec::new())
    }

    /// The lists `lists`, in their order: a request any blocks is blocked.
    pub fn of(lists: Vec<BlockList>) -> Self {
        let rules = lists
            .into_iter()
            .fold(Rules::empty(), |rules, list| rules.with(list.0));
        Self {
            rules: Arc::new(rules),
        }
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

/// What the interception asks a live page's requests of, made for each page
/// ([`crate::judge::Judge::interception`]): a clone is of the same page.
#[derive(Debug, Clone)]
pub struct Interception {
    own: Arc<Rules>,
    media: Arc<Rules>,
    leaving: Arc<[Leaving]>,
    lists: Arc<Rules>,
    vendors: Arc<Vendors>,
    /// The scripts the page loaded, by their place ([`Interception::of_page`]).
    scripts: Arc<PageScripts>,
    /// What a document's own site is ([`Interception::is_another_site`]).
    own_sites: OwnSites,
}

/// The request to `url` of `kind` (of the main frame: `main_frame`), asked for by the document at
/// `from`, as the rules match it.
fn asked<'a>(
    url: &'a Url,
    from: Option<&'a Url>,
    kind: RequestKind,
    main_frame: bool,
) -> Option<Asked<'a>> {
    let host = url.host_str()?;
    let source_host = from.and_then(Url::host_str).unwrap_or("");
    Some(Asked {
        url: url.as_str(),
        host,
        source_host,
        kind: listed(kind, main_frame).0,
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
            scripts: Arc::default(),
            own_sites: seed.own_sites.clone(),
        }
    }

    /// Of a browser's page that loaded `scripts` in its earlier steps: the places it learned are
    /// kept for its whole life, and what it loads from now on is learned there.
    #[must_use]
    pub(crate) fn of_page(mut self, scripts: Arc<PageScripts>) -> Self {
        self.scripts = scripts;
        self
    }

    /// Which rules may name a request of `kind` (of the main frame: `main_frame`).
    pub fn may_name(&self, kind: RequestKind, main_frame: bool) -> MayName {
        MayName {
            rule: self.own.may_block(kind, main_frame) || self.lists.may_block(kind, main_frame),
            media: self.media.may_block(kind, main_frame),
        }
    }

    /// What the request to `url` of `kind` (of the main frame: `main_frame`) is, asked for by the
    /// document at `from`.
    ///
    /// An anti-bot vendor's request is one on its hosts or paths; or, but a script's load, one to
    /// the place (origin and path) of a script the page loaded whose text is a vendor's
    /// ([`Interception::loads_script`]): a vendor's script sends what it measured back to its own
    /// address, which a site may serve from a scrambled path of its own (2026-12-07). A
    /// script is read once, as its load ends ([`Interception::script_ended`]).
    pub async fn of(
        &self,
        url: &Url,
        from: Option<&Url>,
        kind: RequestKind,
        main_frame: bool,
    ) -> Listing {
        if self.vendors.is_request(url) {
            return Listing::AntiBot;
        }
        if kind != RequestKind::Script && self.scripts.sent_back_to(url, &self.vendors).await {
            return Listing::AntiBot;
        }
        let Some(asked) = asked(url, from, kind, main_frame) else {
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

    /// Whether the request to `url` goes to another site than the document at `from` asking for it,
    /// or that document is not known: the judge's one recognition of a site's own, sister sites and
    /// shared hosting among it (`OwnSites::is_another_site`, which readiness reads too).
    pub fn is_another_site(&self, url: &Url, from: Option<&Url>) -> bool {
        self.own_sites.is_another_site(url, from)
    }

    /// What the items whose rule names the request to `url` of `kind` (of the main frame:
    /// `main_frame`) say it leaves standing on its page (`leaves`).
    pub fn leaves(
        &self,
        url: &Url,
        from: Option<&Url>,
        kind: RequestKind,
        main_frame: bool,
    ) -> Vec<String> {
        if self.leaving.is_empty() {
            return Vec::new();
        }
        let Some(asked) = asked(url, from, kind, main_frame) else {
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

    /// The page sends for a script from `url` as its request `id`, its reply's body read by `read`
    /// once it came: a request to the same place is a vendor's when the script's text is
    /// ([`Interception::of`]), read as its load ends ([`Interception::script_ended`]). A reader of
    /// the same body is given back.
    pub(crate) fn loads_script(&self, id: &str, url: &Url, read: ReadBody) -> ReadBody {
        self.scripts.loads(id, url, read)
    }

    /// The load of the page's request `id` ended (`failed`: with no reply): a script it sent for
    /// ([`Interception::loads_script`]) is read now, once, while the tool holds its body, and
    /// told a vendor's or not by its text; a failed read is reported with why. The reading, when
    /// it is such a script, which gives the body it read.
    pub(crate) fn script_ended(
        &self,
        id: &str,
        failed: bool,
    ) -> Option<BoxFuture<'static, Option<Bytes>>> {
        self.scripts.ended(id, failed, self.vendors.clone())
    }

    /// Whether a script's, style sheet's or font's address names its content.
    pub fn is_content_hashed(&self, url: &Url) -> bool {
        hashed::is_content_hashed(url)
    }
}
