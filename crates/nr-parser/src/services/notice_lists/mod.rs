//! The notice lists as the worker downloaded them, compiled for the page side to tell notices by
//! ([`NoticeLists`]), each list on its own, and held as every fetched kind is ([`HeldFetched`]).

use nr_shared::seed::fetched::{FetchedKind, NOTICE_LISTS};
use nr_shared::seed::{HeldFetched, SeedStore};

use crate::page::{NoticeLists, Pages, Refused};

impl FetchedKind for NoticeLists {
    const NAME: &'static str = NOTICE_LISTS;
    const REFUSED_DOES: &'static str = "TELLS NO NOTICE";

    fn compile(texts: &[(String, String)]) -> Self {
        NoticeLists::compile(texts)
    }

    fn compiled(&self) -> &[String] {
        NoticeLists::compiled(self)
    }

    fn refused(&self) -> &[Refused] {
        NoticeLists::refused(self)
    }
}

/// The lists `pages` tells notices by, taken from `store` now and, once given to
/// [`nr_shared::seed::follow`], at each write of them.
pub(crate) async fn hold<S: SeedStore>(store: S, pages: Pages) -> HeldFetched<NoticeLists, S> {
    HeldFetched::start(store, move |lists: NoticeLists| {
        if lists.unread() > 0 {
            tracing::warn!(
                rules = lists.unread(),
                "notice lists: hiding rules that are no CSS the parser reads tell no notice"
            );
        }
        pages.replace_notices(lists);
    })
    .await
}
