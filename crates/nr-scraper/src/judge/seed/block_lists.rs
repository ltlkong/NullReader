//! The block lists as the worker downloaded them (fetched seed data of the kind
//! [`nr_shared::seed::fetched::BLOCK_LISTS`], each list's text a set by its address: the lists the
//! worker's configuration names), compiled for the judge to block by
//! ([`crate::judge::BlockLists`]), each list on its own, and held as every fetched kind is
//! ([`HeldFetched`]).

use crate::judge::{BlockList, BlockLists, Judge};
use nr_shared::seed::fetched::{BLOCK_LISTS, FetchedKind};
use nr_shared::seed::{HeldFetched, SeedStore};

impl FetchedKind for BlockLists {
    const NAME: &'static str = BLOCK_LISTS;
    const REFUSED_DOES: &'static str = "BLOCKS NOTHING";
    type List = BlockList;

    fn compile(text: &str) -> Result<BlockList, String> {
        BlockList::compile(text)
    }

    fn merge(lists: Vec<BlockList>) -> Self {
        BlockLists::of(lists)
    }
}

/// The lists `judge` blocks by, taken from `store` now and, once given to
/// [`nr_shared::seed::follow`], at each write of them.
pub(crate) async fn hold<S: SeedStore>(store: S, judge: Judge) -> HeldFetched<BlockLists, S> {
    HeldFetched::start(store, move |lists| judge.replace_block_lists(lists)).await
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/seed/block_lists.rs"]
mod tests;
