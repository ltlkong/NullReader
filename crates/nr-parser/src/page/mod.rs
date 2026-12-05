//! The page side of a parser.

mod caller;
mod element;
mod notices;
mod parts;
mod reading;
mod seed;
mod side;

/// The page side for this crate's tests, as nr-testing gives it to others.
#[cfg(test)]
#[path = "../../tests/support/page/mod.rs"]
pub(crate) mod pages;

use std::sync::Arc;

use arc_swap::ArcSwap;
use html_markdown::{Chosen, ParsedPage};
use nr_shared::seed::{self as seeds, HeldSet, SeedStore};
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::services::notice_lists;

pub use self::caller::PageCaller;
pub use self::notices::{NoticeLists, PageNotices, Refused};
pub use self::parts::{FramePart, PageLink, PageParts, Paging};
pub use self::reading::PageReading;
pub use self::seed::ParserSeed;
pub use self::side::ListSide;

/// What a parser holds of pages.
#[derive(Debug, Clone)]
pub struct Pages {
    parts: Arc<ArcSwap<PageParts>>,
    notices: Arc<ArcSwap<NoticeLists>>,
}

impl Pages {
    /// The pages of the page parts `parts`, with the notice lists `notices`.
    pub fn new(parts: PageParts, notices: NoticeLists) -> Self {
        Self {
            parts: Arc::new(ArcSwap::from_pointee(parts)),
            notices: Arc::new(ArcSwap::from_pointee(notices)),
        }
    }

    /// The pages of the parsers' seed `store` holds, with the notice lists as the worker downloaded
    /// them, followed until `shutdown`.
    pub(crate) async fn start(
        store: Arc<dyn SeedStore>,
        shutdown: CancellationToken,
    ) -> anyhow::Result<Self> {
        let (parts, version) = seeds::load::<ParserSeed>(&store).await?;
        tracing::info!(version = ?version, "parser seed set loaded for the page parts");
        let pages = Self::new(parts, NoticeLists::none());
        let notices = notice_lists::hold(store.clone(), pages.clone()).await;
        let into = pages.clone();
        seeds::follow(
            store.as_ref(),
            vec![
                Box::new(HeldSet::<ParserSeed, _>::new(
                    store.clone(),
                    version,
                    move |parts| into.replace_parts(parts),
                )),
                Box::new(notices),
            ],
            shutdown,
        )
        .await;
        Ok(pages)
    }

    /// What is left out of the page at `url` (its address as fetched).
    pub fn leaving_out(&self, url: &Url) -> LeavingOut {
        let parts = self.parts.load_full();
        let notices = self.notices.load().page(url);
        LeavingOut { parts, notices }
    }

    /// What the page parts say of `page`, asked of its elements.
    pub fn reading<'p>(&self, page: &'p ParsedPage) -> PageReading<'p> {
        let parts = self.parts.load_full();
        PageReading::new(parts, page)
    }

    /// The page parts of a new set, which checked when it was taken ([`nr_shared::seed::HeldSet`]:
    /// a set that does not is not taken, and the parts in use are kept).
    fn replace_parts(&self, parts: PageParts) {
        self.parts.store(Arc::new(parts));
    }

    pub(crate) fn replace_notices(&self, notices: NoticeLists) {
        self.notices.store(Arc::new(notices));
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/mod.rs"]
mod tests;

/// What is left out of one page: what its converter is given.
#[derive(Debug)]
pub struct LeavingOut {
    parts: Arc<PageParts>,
    notices: PageNotices,
}

impl LeavingOut {
    /// The selectors of the page's notices the lists name for every page and for its host, chosen
    /// of those compiled once with the lists ([`html_markdown::Options::leave_out`]).
    pub fn selectors(&self) -> Chosen<'_> {
        self.notices.selectors()
    }

    /// What the page side tells the shared reading of the lists of `page`, the page it leaves out
    /// of.
    pub fn side<'a>(&'a self, page: &'a ParsedPage) -> ListSide<'a> {
        ListSide::new(self, page)
    }

    /// The caller that answers for each element of `page`, the page it leaves out of
    /// ([`html_markdown::LeaveOut`]).
    pub fn caller<'a>(&'a self, page: &'a ParsedPage) -> PageCaller<'a> {
        PageCaller::new(self, page)
    }

    /// The page a link's label alone names beside the page it is on: what a pager's item is told
    /// by.
    pub fn paging_of_label(&self, label: &str) -> Option<Paging> {
        self.parts.paging_of_label(label)
    }
}
