//! Seed data in the worker ([`nr_shared::seed`]).

use std::collections::BTreeMap;

use anyhow::Context;
use nr_shared::seed::{Applied, SeedSets, SeedStore, SetDir};

mod sets;

pub(crate) use sets::{ListError, SeedService, check_name, fetched_kind};

/// Every configured kind's sets where they are stored.
pub(crate) struct Seeds<S> {
    kinds: Vec<SeedSets<S>>,
}

impl<S: SeedStore + Clone> Seeds<S> {
    /// The `configured` sets of each kind it names, in `store`.
    pub(crate) fn new(store: S, configured: &BTreeMap<String, Vec<SetDir>>) -> Self {
        let kinds = configured
            .iter()
            .map(|(kind, dirs)| SeedSets::new(store.clone(), kind, dirs.clone()))
            .collect();
        Self { kinds }
    }

    /// Load what Valkey does not hold of every kind (see the module), and log what was done.
    pub(crate) async fn start(&self) -> anyhow::Result<()> {
        for sets in &self.kinds {
            start(sets).await?;
        }
        Ok(())
    }
}

async fn start<S: SeedStore>(sets: &SeedSets<S>) -> anyhow::Result<()> {
    let kind = sets.kind();
    let shown = sets
        .dirs()
        .iter()
        .map(|d| format!("{}: {}", d.name, d.dir.display()))
        .collect::<Vec<_>>()
        .join(", ");
    match sets
        .start()
        .await
        .with_context(|| format!("{kind} seed ({shown})"))?
    {
        Applied::Unchanged { version } => tracing::info!(
            kind,
            sets = %shown,
            version = version.as_deref().unwrap_or("none"),
            "seed: every set is in Valkey; no directory read"
        ),
        Applied::Written {
            version,
            from_files,
        } => tracing::info!(
            kind,
            sets = %shown,
            %version,
            from_directories = ?from_files,
            "seed: sets written as their directories hold them"
        ),
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../tests/unit/services/seeds/mod.rs"]
mod tests;
