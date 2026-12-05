//! Fetched data: a kind of seed data whose sets a service writes (it downloads them) rather than a
//! worker loading them from directories.

use super::{SeedStore, Swap, new_version};
use crate::bus::BusError;

/// The kind of the block lists' texts.
pub const BLOCK_LISTS: &str = "block-lists";

/// The kind of the notice lists' texts.
pub const NOTICE_LISTS: &str = "notice-lists";

/// The names of `kind`'s sets held, with the stamp they were read at.
///
/// # Errors
/// [`BusError`] when the store cannot be read.
pub async fn names(
    store: &impl SeedStore,
    kind: &str,
) -> Result<(Option<String>, Vec<String>), BusError> {
    store.names(kind).await
}

/// In one step: store each of `write` (name, text) in the place of the set of that name and remove
/// the sets `drop`, keeping the others.
///
/// # Errors
/// [`BusError`] when the store cannot be read or refuses the write.
pub async fn write(
    store: &impl SeedStore,
    kind: &str,
    write: &[(String, String)],
    drop: &[String],
) -> Result<String, BusError> {
    loop {
        let (read_at, _) = store.names(kind).await?;
        let version = new_version();
        let swap = Swap {
            read_at: read_at.as_deref(),
            order: None,
            write,
            drop,
            version: &version,
        };
        if store.swap(kind, &swap).await? {
            return Ok(version);
        }
        // Another writer was first: its stamp is read again.
    }
}

/// A text of a fetched kind that does not compile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// The text's name (a list's address).
    pub list: String,
    /// Why it does not compile.
    pub why: String,
}

/// A fetched kind as a process holds it.
pub trait FetchedKind: Send + Sync + Sized + 'static {
    /// The kind's name ([`BLOCK_LISTS`], [`NOTICE_LISTS`]).
    const NAME: &'static str;
    /// What a text that does not compile does until a copy of it that compiles comes.
    const REFUSED_DOES: &'static str;

    /// `texts` (name, text) compiled, each on its own.
    fn compile(texts: &[(String, String)]) -> Self;

    /// The names of the texts compiled.
    fn compiled(&self) -> &[String];

    /// The texts that do not compile.
    fn refused(&self) -> &[Refused];
}
