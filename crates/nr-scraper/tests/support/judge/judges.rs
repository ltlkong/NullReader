//! Judges for tests: by the base seed directory, or with rules of a test's own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use nr_scraper::judge::seed::{DocumentKind, JudgeSeed, Rule, Seeds, Vendor};
use nr_scraper::judge::tree::Packages;
use nr_scraper::judge::{Compiled, Judge, Judgement, Limits, Reply};
use nr_shared::model::Means;
use nr_shared::seed::{NamedSet, SeedKind, files};
use nr_shared::site::UrlCleaner;
use nr_shared::time::Clock;
use nr_testing::site::PassThrough;

/// What `future` gives, waited for here: for a test that is no task of a runtime.
pub fn wait<T>(future: impl Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .expect("a runtime for a test")
        .block_on(future)
}

/// The base seed directory (`seed/scraper/judge`), which every product loads.
pub fn base_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|folder| folder.join("seed/scraper/judge"))
        .find(|dir| dir.is_dir())
        .expect("the base seed directory")
}

/// Read `dirs`, in order, and merge them into one set, each a set named by its path.
///
/// # Errors
/// A message naming the directory and why, when one is not there or cannot be read, or the sets do
/// not merge (`JudgeSeed::merge`).
pub fn read_dirs(dirs: &[PathBuf]) -> Result<Seeds, String> {
    let sets = dirs
        .iter()
        .map(|dir| set(dir))
        .collect::<Result<Vec<_>, String>>()?;
    JudgeSeed::merge(&sets)
}

/// The set `dirs` hold, compiled.
pub fn compiled(dirs: &[PathBuf]) -> Compiled {
    let seeds = read_dirs(dirs).expect("the seed directories read and merge");
    Compiled::compile(seeds).expect("the seed set compiles")
}

/// The directory `dir` read as a set named by its path.
fn set(dir: &Path) -> Result<NamedSet, String> {
    Ok(NamedSet {
        name: dir.display().to_string(),
        files: files::read_dir(dir)?,
    })
}

/// When the tests' judges judge (unix ms): their simulated clock's start.
pub const JUDGED_AT_MS: u64 = 1_790_000_000_000;

fn judge(set: Compiled, cleaner: Arc<dyn UrlCleaner>) -> Judge {
    Judge::new(
        nr_shared::seed::Held::new(set),
        Limits::default(),
        cleaner,
        Clock::simulated(JUDGED_AT_MS),
    )
}

/// A judge by the seed directories `dirs`, in order.
pub fn of_dirs(dirs: &[PathBuf]) -> Judge {
    judge(compiled(dirs), Arc::new(PassThrough))
}

/// A judge by the base seed directory.
pub fn base() -> Judge {
    judge(compiled(&[base_dir()]), Arc::new(PassThrough))
}

/// The base seed's set with no rules.
pub fn without_rules(cleaner: Arc<dyn UrlCleaner>) -> Judge {
    let mut seeds = base_seeds();
    seeds.rules.clear();
    judge(
        Compiled::compile(seeds).expect("the base seed compiles"),
        cleaner,
    )
}

/// The base seed's set with `yaml`'s rules in place of its own; every vendor they name is declared.
pub fn with_rules(yaml: &str) -> Compiled {
    Compiled::compile(seeds_with_rules(yaml)).expect("the rules compile")
}

/// A judge by [`with_rules`], its tree layer working by `packages`.
pub fn judge_with_rules_by(yaml: &str, packages: Packages) -> Judge {
    judge(
        Compiled::compile_with(seeds_with_rules(yaml), packages).expect("the rules compile"),
        Arc::new(PassThrough),
    )
}

/// What `judge` judges `html`, a whole document a site sent with `status`.
pub async fn judged(judge: &Judge, status: u16, html: &str) -> Option<Judgement> {
    let mut inspector = judge.inspector(Some(DocumentKind::Sent), &http::HeaderMap::new());
    let mut judging = judge.reply(
        Reply {
            status,
            headers: &http::HeaderMap::new(),
            asked_url: "https://shop.example/item/1",
            final_url: "https://shop.example/item/1",
        },
        &inspector,
    );
    let document = Bytes::copy_from_slice(html.as_bytes());
    inspector.feed(&document);
    inspector.end();
    judging
        .conclude(&mut inspector, &[document])
        .await
        .unwrap_or_else(|e| panic!("the page is judged: {e}"))
}

fn seeds_with_rules(yaml: &str) -> Seeds {
    let rules: Vec<Rule> = serde_saphyr::from_str(yaml).expect("the rules read");
    let mut seeds = base_seeds();
    for vendor in rules.iter().filter_map(|r| r.vendor.clone()) {
        if !seeds.vendors.iter().any(|v| v.id == vendor) {
            seeds.vendors.push(Vendor {
                id: vendor,
                hosts: Vec::new(),
                paths: Vec::new(),
                scripts: Vec::new(),
                checks: BTreeMap::default(),
            });
        }
    }
    seeds.rules = rules;
    // The base seed's conditions go with its rules, but the one its probe names a loader by.
    let probe_reads = seeds
        .probe
        .as_ref()
        .and_then(|p| p.loaders.named.strip_prefix('$'))
        .map(str::to_string);
    seeds
        .conditions
        .retain(|c| Some(&c.id) == probe_reads.as_ref());
    seeds
}

/// A judge by [`with_rules`].
pub fn judge_with_rules(yaml: &str) -> Judge {
    judge(with_rules(yaml), Arc::new(PassThrough))
}

/// A judge by the base seed directory and, after it, one holding `files`, as a product adds its
/// own.
pub fn layered(files: &[(&str, &str)]) -> Judge {
    let base = set(&base_dir()).expect("the base seed directory reads");
    let extra = NamedSet {
        name: "test".into(),
        files: files
            .iter()
            .map(|(name, text)| (name.to_string(), text.to_string()))
            .collect(),
    };
    let seeds = JudgeSeed::merge(&[base, extra]).expect("the layered seed merges");
    judge(
        Compiled::compile(seeds).expect("the layered seed compiles"),
        Arc::new(PassThrough),
    )
}

/// A judgement as the judge makes one, by rule `r`: `check` is one of the base seed's.
pub fn judgement(means: Means, check: Option<&str>, vendor: Option<&str>) -> Judgement {
    let check = check.map(|id| {
        base_seeds()
            .checks
            .into_iter()
            .find(|c| c.id.as_str() == id)
            .unwrap_or_else(|| panic!("no check {id} in the base seed"))
    });
    Judgement {
        means,
        rule: "r".into(),
        vendor: vendor.map(str::to_string),
        check,
        drawn_in: None,
        retry_after_ms: Some(9_000),
        own_requests: false,
    }
}

fn base_seeds() -> Seeds {
    read_dirs(&[base_dir()]).expect("the base seed reads")
}
