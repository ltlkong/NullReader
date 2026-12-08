//! Fetched data: a kind of seed data whose sets a service writes (it downloads them) rather than a
//! worker loading them from directories.

use super::{SeedStore, Swap, new_version};
use crate::stores::BusError;

/// The kind of the block lists' texts.
pub const BLOCK_LISTS: &str = "block-lists";

/// The kind of the notice lists' texts.
pub const NOTICE_LISTS: &str = "notice-lists";

/// Every fetched kind: none is loaded from directories, listed or uploaded as a set.
pub const KINDS: [&str; 2] = [BLOCK_LISTS, NOTICE_LISTS];

/// Whether `kind` is a fetched kind.
pub fn is_fetched(kind: &str) -> bool {
    KINDS.contains(&kind)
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

/// A fetched kind as a process holds it: what it gives is how one text compiles and how the lists
/// compiled make one; each text is compiled on its own ([`Compiled`]).
pub trait FetchedKind: Send + Sync + Sized + 'static {
    /// The kind's name ([`BLOCK_LISTS`], [`NOTICE_LISTS`]).
    const NAME: &'static str;
    /// What a text that does not compile does until a copy of it that compiles comes.
    const REFUSED_DOES: &'static str;
    /// One text compiled.
    type List: Send;

    /// One list's `text` compiled.
    ///
    /// # Errors
    /// Why it does not compile.
    fn compile(text: &str) -> Result<Self::List, String>;

    /// The lists that compiled, in their order, made one.
    fn merge(lists: Vec<Self::List>) -> Self;
}

/// A fetched kind's texts compiled, each on its own: a text that does not compile is refused, the
/// others are used.
#[derive(Debug)]
pub struct Compiled<K> {
    /// The texts that compiled, made one.
    pub lists: K,
    /// The names of the texts that compiled, in their order.
    pub compiled: Vec<String>,
    /// The texts that do not compile.
    pub refused: Vec<Refused>,
}

impl<K: FetchedKind> Compiled<K> {
    /// `texts` (name, text) compiled, each on its own.
    pub fn of(texts: &[(String, String)]) -> Self {
        let mut lists = Vec::with_capacity(texts.len());
        let mut compiled = Vec::with_capacity(texts.len());
        let mut refused = Vec::new();
        for (name, text) in texts {
            match K::compile(text) {
                Ok(list) => {
                    lists.push(list);
                    compiled.push(name.clone());
                }
                Err(why) => refused.push(Refused {
                    list: name.clone(),
                    why,
                }),
            }
        }
        Self {
            lists: K::merge(lists),
            compiled,
            refused,
        }
    }
}
