//! URL cleaners for tests, and the base's URL cleaning rules read from their seed directory.

use std::path::{Path, PathBuf};

use nr_shared::seed::{NamedSet, SeedKind, files::read_dir};
use nr_shared::site::{Refused, UrlCleanSeed, UrlCleaner, UrlRules};
use url::Url;

/// Removes nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct PassThrough;

impl UrlCleaner for PassThrough {
    fn clean(&self, url: &Url) -> Result<Url, Refused> {
        Ok(url.clone())
    }
}

/// Removes one named query parameter.
#[derive(Debug, Clone, Copy)]
pub struct Drops(pub &'static str);

impl UrlCleaner for Drops {
    fn clean(&self, url: &Url) -> Result<Url, Refused> {
        let mut out = url.clone();
        let kept: Vec<(String, String)> = url
            .query_pairs()
            .filter(|(k, _)| k != self.0)
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if kept.is_empty() {
            out.set_query(None);
        } else {
            out.query_pairs_mut().clear().extend_pairs(kept);
        }
        Ok(out)
    }
}

/// Refuses every address of the host it names, as rules whose provider names the whole address do.
#[derive(Debug, Clone, Copy)]
pub struct Refuses(pub &'static str);

impl UrlCleaner for Refuses {
    fn clean(&self, url: &Url) -> Result<Url, Refused> {
        if url.host_str() == Some(self.0) {
            return Err(Refused::Complete {
                provider: self.0.to_string(),
            });
        }
        Ok(url.clone())
    }
}

/// The base's URL cleaning rules' seed directory (`seed/url-clean`).
pub fn base_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|folder| folder.join("seed/url-clean"))
        .find(|dir| dir.is_dir())
        .expect("the base's url-clean seed directory")
}

/// The URL cleaning rules of the seed directories `dirs`, read in their order as the worker loads
/// `worker.seeds.url-clean`.
///
/// # Errors
/// A message saying why: a directory that is not there or cannot be read, or sets that do not merge
/// or compile (`UrlCleanSeed::merge`).
pub fn rules_of(dirs: &[PathBuf]) -> Result<UrlRules, String> {
    let sets = dirs
        .iter()
        .map(|dir| {
            let folder = dir.ancestors().nth(2).and_then(Path::file_name);
            Ok(NamedSet {
                name: folder.map_or("set".into(), |n| n.to_string_lossy().into_owned()),
                files: read_dir(dir)?,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    UrlCleanSeed::compile(UrlCleanSeed::merge(&sets)?)
}

/// The base's URL cleaning rules, compiled.
pub fn base_rules() -> UrlRules {
    rules_of(&[base_dir()]).expect("the base's url-clean set checks and compiles")
}
