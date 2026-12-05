//! What a kind of seed data supplies: what the services that take its sets check them by.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;

/// A set's documents: each by its name (a seed file's) with its text.
pub type Docs = BTreeMap<String, String>;

/// One set: its name and its documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedSet {
    /// The set's name.
    pub name: String,
    /// Its documents.
    pub docs: Docs,
}

impl NamedSet {
    /// The YAML list of `T` in `document`.
    ///
    /// # Errors
    /// `<set>/<document>: <why>` when the document does not read as a list of `T`.
    pub fn list<T: DeserializeOwned>(&self, document: &str) -> Result<Vec<T>, String> {
        Ok(self.one::<Vec<T>>(document)?.unwrap_or_default())
    }

    /// The YAML value of type `T` in `document`.
    ///
    /// # Errors
    /// `<set>/<document>: <why>` when the document does not read as a `T`.
    pub fn one<T: DeserializeOwned>(&self, document: &str) -> Result<Option<T>, String> {
        match self.docs.get(document) {
            Some(text) => read(&format!("{}/{document}", self.name), text),
            None => Ok(None),
        }
    }
}

/// The YAML `text` read as a `T`, none when it is empty; `at` names it in the error, `<at>: <why>`.
///
/// # Errors
/// `<at>: <why>` when the text does not read as a `T`.
pub fn read<T: DeserializeOwned>(at: &str, text: &str) -> Result<Option<T>, String> {
    serde_saphyr::from_str(text).map_err(|e| format!("{at}: {e}"))
}

/// A kind of seed data, as the services that take its sets know it.
pub trait SeedKind: Send + Sync + 'static {
    /// The kind's name: its keys (`nr:seed:<name>:…`), its entry in `worker.seeds`, its routes.
    const NAME: &'static str;
    /// The documents a set may hold, in the order they are read.
    const DOCUMENTS: &'static [&'static str];
    /// The sets merged.
    type Merged: Send;
    /// What a holder compiles from the merged set and works with.
    type Held: Send + 'static;

    /// Check `sets`, in their order, and merge them into one.
    ///
    /// # Errors
    /// Why the sets do not check, naming the set, the document and the item.
    fn merge(sets: &[NamedSet]) -> Result<Self::Merged, String>;

    /// Compile the merged set for use.
    ///
    /// # Errors
    /// Why the merged set does not compile (a pattern in it that does not, for one).
    fn compile(merged: Self::Merged) -> Result<Self::Held, String>;
}
