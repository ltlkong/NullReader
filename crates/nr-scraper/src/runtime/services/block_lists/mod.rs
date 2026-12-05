//! The block lists as the worker downloaded them (fetched seed data of the kind
//! [`nr_shared::seed::fetched::BLOCK_LISTS`], each list's text a set by its address: the lists the
//! worker's configuration names), compiled for the judge to block by
//! ([`crate::judge::BlockLists`]), each list on its own, and held as every fetched kind is
//! ([`HeldFetched`]).

use crate::judge::{BlockLists, Judge, Refused};
use nr_shared::seed::fetched::{BLOCK_LISTS, FetchedKind};
use nr_shared::seed::{HeldFetched, SeedStore};

impl FetchedKind for BlockLists {
    const NAME: &'static str = BLOCK_LISTS;
    const REFUSED_DOES: &'static str = "BLOCKS NOTHING";

    fn compile(texts: &[(String, String)]) -> Self {
        BlockLists::compile(texts)
    }

    fn compiled(&self) -> &[String] {
        BlockLists::compiled(self)
    }

    fn refused(&self) -> &[Refused] {
        BlockLists::refused(self)
    }
}

/// The lists `judge` blocks by, taken from `store` now and, once given to
/// [`nr_shared::seed::follow`], at each write of them.
pub(crate) async fn hold<S: SeedStore>(store: S, judge: Judge) -> HeldFetched<BlockLists, S> {
    HeldFetched::start(store, move |lists| judge.replace_block_lists(lists)).await
}

#[cfg(test)]
#[path = "../../../../tests/unit/runtime/services/block_lists/mod.rs"]
mod tests;
