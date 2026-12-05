//! A kind's sets as writers store them.

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::files::read_dir;
use super::{Docs, NamedSet, SeedStore, Stored, Swap, new_version};
use crate::bus::BusError;

/// A configured set: its name, and the directory that is its starting content.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetDir {
    /// The set's name.
    pub name: String,
    /// The directory whose files are its starting content.
    pub dir: PathBuf,
}

/// The body of an upload: the whole set, each document by its name with its text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct SetUpload {
    /// Document name (a seed file's, for example `rules.yaml`) -> its text.
    pub files: Docs,
}

/// The answer to an upload that took effect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetApplied {
    /// The kind of seed data.
    pub kind: String,
    /// The set that was replaced.
    pub set: String,
    /// The kind's new version stamp, which readers were told.
    pub version: String,
}

/// A kind's sets as stored, in their order: what the worker lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetsListed {
    /// The kind's version stamp.
    pub version: String,
    /// Its sets, in the order the services that take them merge them.
    pub sets: Vec<SetListed>,
}

/// One set as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SetListed {
    /// The set's name.
    pub name: String,
    /// Document name -> its text.
    pub files: Docs,
}

impl SetsListed {
    /// What `stored` lists; `None` when it holds no set in an order.
    ///
    /// # Errors
    /// [`BusError::Encode`] (its JSON error) when a set as stored does not read as a set's
    /// documents.
    pub fn of(stored: &Stored) -> Result<Option<Self>, BusError> {
        let Some(version) = stored.version.clone() else {
            return Ok(None);
        };
        if stored.order.is_empty() {
            return Ok(None);
        }
        let sets = stored
            .order
            .iter()
            .map(|name| -> Result<SetListed, BusError> {
                let files: Docs = match stored.sets.get(name) {
                    Some(json) => serde_json::from_str(json)?,
                    None => Docs::new(),
                };
                Ok(SetListed {
                    name: name.clone(),
                    files,
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(Self { version, sets }))
    }
}

/// Whether `name` can name a kind or a set: 1-64 of a-z, 0-9, `-`, `_`.
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

/// Whether `sets` can be configured: at least one, every name valid and written once.
///
/// # Errors
/// Why they cannot: none is listed, a name is not valid, or a name is written twice.
pub fn check_sets(sets: &[SetDir]) -> Result<(), String> {
    if sets.is_empty() {
        return Err("must list at least one set".into());
    }
    for (n, set) in sets.iter().enumerate() {
        if !is_valid_name(&set.name) {
            return Err(format!(
                "set name {:?} must be 1-64 of a-z, 0-9, '-', '_'",
                set.name
            ));
        }
        if sets[..n].iter().any(|s| s.name == set.name) {
            return Err(format!("set name {:?} is written twice", set.name));
        }
    }
    Ok(())
}

/// What a start did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// Every configured set is stored, in the configured order: nothing was written.
    Unchanged {
        /// The kind's version stamp, as stored.
        version: Option<String>,
    },
    /// Written under `version`: the sets read `from_files` because none was stored, and the order.
    Written {
        /// The kind's new version stamp.
        version: String,
        /// The sets read from their directories, by name.
        from_files: Vec<String>,
    },
}

/// Why a start wrote nothing.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// A configured set's directory cannot be read.
    #[error("{0}")]
    Unread(String),
    /// The store could not be read or refused the write.
    #[error(transparent)]
    Store(#[from] BusError),
}

/// Why an upload wrote nothing.
#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    /// The upload names a set that is not in the order stored.
    #[error("no {kind} seed set is named {name:?} here; the sets are, in their order: {sets}")]
    Unknown {
        /// The kind of seed data.
        kind: String,
        /// The set the upload names.
        name: String,
        /// The sets, in their order; `none` when none is stored.
        sets: String,
    },
    /// The store could not be read or refused the write (or the set could not be written as JSON).
    #[error(transparent)]
    Store(#[from] BusError),
}

/// One kind's configured sets where they are stored.
#[derive(Debug)]
pub struct SeedSets<S> {
    store: S,
    kind: Arc<str>,
    dirs: Arc<[SetDir]>,
}

impl<S: Clone> Clone for SeedSets<S> {
    fn clone(&self) -> Self {
        Self {
            store: self.store.clone(),
            kind: self.kind.clone(),
            dirs: self.dirs.clone(),
        }
    }
}

impl<S: SeedStore> SeedSets<S> {
    /// The sets `dirs` of `kind`, in their order, stored in `store`.
    pub fn new(store: S, kind: &str, dirs: Vec<SetDir>) -> Self {
        Self {
            store,
            kind: kind.into(),
            dirs: dirs.into(),
        }
    }

    /// The kind of seed data.
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The configured sets, in their order.
    pub fn dirs(&self) -> &[SetDir] {
        &self.dirs
    }

    /// At start: read from its directory each configured set the store holds no copy of, and make
    /// the order the configured sets'.
    ///
    /// # Errors
    /// [`StartError::Unread`] when the directory of a set the store holds no copy of cannot be
    /// read.
    pub async fn start(&self) -> Result<Applied, StartError> {
        let order: Vec<String> = self.dirs.iter().map(|d| d.name.clone()).collect();
        loop {
            let stored = self.store.read(&self.kind).await?;
            let missing: Vec<SetDir> = self
                .dirs
                .iter()
                .filter(|d| !stored.sets.contains_key(&d.name))
                .cloned()
                .collect();
            if missing.is_empty() && stored.order == order {
                return Ok(Applied::Unchanged {
                    version: stored.version,
                });
            }
            // Reading directories is not work for a thread that serves requests.
            let write = match tokio::task::spawn_blocking(move || read_dirs(&missing)).await {
                Ok(write) => write?,
                Err(panic) => std::panic::resume_unwind(panic.into_panic()),
            };
            let version = new_version();
            let swap = Swap {
                read_at: stored.version.as_deref(),
                order: Some(&order),
                write: &write,
                drop: &[],
                version: &version,
            };
            if self.store.swap(&self.kind, &swap).await? {
                return Ok(Applied::Written {
                    version,
                    from_files: write.into_iter().map(|(name, _)| name).collect(),
                });
            }
            // Another writer was first: the store is read again.
        }
    }
}

/// Each of `dirs` read, as stored: its name, the JSON of its documents.
fn read_dirs(dirs: &[SetDir]) -> Result<Vec<(String, String)>, StartError> {
    dirs.iter()
        .map(|dir| -> Result<(String, String), StartError> {
            let docs = read_dir(&dir.dir).map_err(StartError::Unread)?;
            let json = serde_json::to_string(&docs).map_err(BusError::from)?;
            Ok((dir.name.clone(), json))
        })
        .collect()
}

/// Replace the whole set `upload` names by it, in `kind`'s sets as stored.
///
/// # Errors
/// [`UploadError::Unknown`] when the order stored does not name the set.
pub async fn upload<S: SeedStore>(
    store: &S,
    kind: &str,
    upload: NamedSet,
) -> Result<String, UploadError> {
    let set = serde_json::to_string(&upload.docs).map_err(BusError::from)?;
    let write = [(upload.name.clone(), set)];
    loop {
        let stored = store.read(kind).await?;
        if !stored.order.contains(&upload.name) {
            return Err(UploadError::Unknown {
                kind: kind.to_string(),
                name: upload.name,
                sets: if stored.order.is_empty() {
                    "none".into()
                } else {
                    stored.order.join(", ")
                },
            });
        }
        let version = new_version();
        let swap = Swap {
            read_at: stored.version.as_deref(),
            order: None,
            write: &write,
            drop: &[],
            version: &version,
        };
        if store.swap(kind, &swap).await? {
            return Ok(version);
        }
        // Another writer was first: the store is read again.
    }
}
