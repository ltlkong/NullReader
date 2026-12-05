//! The proxy seed file (`worker.proxies_file`).

use std::collections::HashSet;
use std::path::Path;

use anyhow::Context;
use nr_shared::model::{LOCAL_SEED_ID, ProxyKind, ProxySeed};
use nr_shared::proxy_pool::ProxyStore;
use nr_shared::seed::files::read_file;

/// Load the seed file at `path` into `store` at `now_ms` unless a seed file was loaded before, and
/// log what was done.
pub(super) async fn load(store: &dyn ProxyStore, path: &Path, now_ms: u64) -> anyhow::Result<()> {
    let shown = path.display().to_string();
    if store.seed_file_loaded().await? {
        tracing::debug!(path = %shown, "proxy seeds: seed file loaded before, not read again");
        return Ok(());
    }
    let text = read_file(path).map_err(anyhow::Error::msg)?;
    let Some(seeds) = text.map(|text| parse(path, &text)).transpose()?.flatten() else {
        tracing::info!(path = %shown, "proxy seeds: no seed file, or nothing in it: nothing loaded");
        return Ok(());
    };
    match store
        .load_seed_file(&seeds, now_ms)
        .await
        .with_context(|| format!("proxy seeds ({shown})"))?
    {
        None => tracing::debug!(path = %shown, "proxy seeds: seed file loaded by another worker"),
        Some(kept) => tracing::info!(
            path = %shown,
            loaded = seeds.len() - kept.len(),
            kept_as_stored = ?kept,
            "proxy seeds: seed file loaded"
        ),
    }
    Ok(())
}

/// The seeds `text` (the file at `path`) lists, each checked, ids unique.
pub(super) fn parse(path: &Path, text: &str) -> anyhow::Result<Option<Vec<ProxySeed>>> {
    let seeds: Option<Vec<ProxySeed>> =
        serde_saphyr::from_str(text).map_err(|err| anyhow::anyhow!("{}: {err}", path.display()))?;
    let seeds = seeds.unwrap_or_default();
    let mut ids = HashSet::new();
    for (index, seed) in seeds.iter().enumerate() {
        let problem = if ids.insert(seed.id.as_str()) {
            check(seed)
        } else {
            Err("another item has the same id".to_string())
        };
        if let Err(problem) = problem {
            anyhow::bail!(
                "{}: item {} (id {:?}): {problem}",
                path.display(),
                index + 1,
                seed.id
            );
        }
    }
    Ok((!seeds.is_empty()).then_some(seeds))
}

fn check(seed: &ProxySeed) -> Result<(), String> {
    if seed.id == LOCAL_SEED_ID || seed.kind == ProxyKind::Local {
        return Err("the `local` seed is built in and cannot be defined in the seed file".into());
    }
    seed.validate()
}

#[cfg(test)]
#[path = "../../../tests/unit/services/proxy_pool/seed_file.rs"]
mod tests;
