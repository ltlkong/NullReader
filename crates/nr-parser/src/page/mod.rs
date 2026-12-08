//! The page side of a parser.

mod element;
mod notices;
mod one;
mod parts;
mod seed;

/// The page side for this crate's tests, as nr-testing gives it to others.
#[cfg(test)]
#[path = "../../tests/support/page/mod.rs"]
pub(crate) mod pages;

use std::sync::Arc;

use arc_swap::ArcSwap;
use doc_markdown::{Chosen, ParsedPage};
use nr_shared::seed::{self as seeds, Held, SeedStore};
use tokio_util::sync::CancellationToken;
use url::Url;

pub use self::notices::NoticeLists;
pub(crate) use self::notices::PageNotices;
pub use self::one::OnePage;
pub use self::parts::PageParts;
pub(crate) use self::parts::{FramePart, PageLink, Paging};
pub use self::seed::ParserSeed;
pub(crate) use self::seed::{BrandingSeed, RecordsSeed, RecordsTablesSeed};

/// What a parser holds of pages.
#[derive(Debug, Clone)]
pub struct Pages {
    parts: Held<ParserSeed>,
    notices: Arc<ArcSwap<NoticeLists>>,
}

impl Pages {
    /// The pages of the page parts `parts`, with the notice lists `notices`.
    pub fn new(parts: PageParts, notices: NoticeLists) -> Self {
        Self {
            parts: Held::new(parts),
            notices: Arc::new(ArcSwap::from_pointee(notices)),
        }
    }

    /// The pages of the parsers' seed `store` holds, with the notice lists as the worker downloaded
    /// them, followed until `shutdown`.
    pub(crate) async fn start(
        store: Arc<dyn SeedStore>,
        shutdown: CancellationToken,
    ) -> anyhow::Result<Self> {
        let (parts, taker) = Held::<ParserSeed>::hold(store.clone()).await?;
        let pages = Self {
            parts,
            notices: Arc::new(ArcSwap::from_pointee(NoticeLists::none())),
        };
        let notices = notices::hold(store.clone(), pages.clone()).await;
        seeds::follow(store.as_ref(), vec![taker, Box::new(notices)], shutdown).await;
        Ok(pages)
    }

    /// What is left out of the page at `url` (its address as fetched); with none (a file uploaded),
    /// only what the notice lists' generic rules hide among the notices. Its page side of the page
    /// parsed is [`LeavingOut::page`].
    pub fn leaving_out(&self, url: Option<&Url>) -> LeavingOut {
        let parts = self.parts.now();
        let notices = self.notices.load().page(url);
        LeavingOut { parts, notices }
    }

    pub(crate) fn replace_notices(&self, notices: NoticeLists) {
        self.notices.store(Arc::new(notices));
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/mod.rs"]
mod tests;

/// What is left out of one page: the page parts in force and the notices the lists name for its
/// address, which its page side ([`OnePage`]) answers by.
#[derive(Debug)]
pub struct LeavingOut {
    parts: Arc<PageParts>,
    notices: PageNotices,
}

impl LeavingOut {
    /// The page side of `page`, the page it leaves out of: the one value every reading of the page
    /// asks what it is apart from its content.
    pub fn page<'a>(&'a self, page: &'a ParsedPage) -> OnePage<'a> {
        OnePage::new(self, page)
    }

    /// The selectors of the page's notices the lists name for every page and for its host, chosen
    /// of those compiled once with the lists.
    pub(crate) fn selectors(&self) -> Chosen<'_> {
        self.notices.selectors()
    }
}
