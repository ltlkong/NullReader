//! Judges for tests: by the base seed directory, or with rules of a test's own.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use nr_scraper::judge::seed::{Dir, DocumentKind, FILES, Read, Rule, Seeds, Vendor, merge};
use nr_scraper::judge::tree::Packages;
use nr_scraper::judge::{Compiled, Judge, Judgement, Limits, Reply, SeedError};
use nr_shared::model::Means;
use nr_shared::seed::files;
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

/// Read `dirs`, in order, into one set.
///
/// # Errors
/// `SeedError` naming the directory and why, when one is not there or cannot be read.
pub fn read_dirs(dirs: &[PathBuf]) -> Result<Option<Read>, SeedError> {
    let read = dirs
        .iter()
        .map(|dir| {
            Ok(Dir::of(
                dir.clone(),
                &files::read_dir(dir).map_err(SeedError)?,
            ))
        })
        .collect::<Result<Vec<_>, SeedError>>()?;
    merge(&read)
}

/// The set `dirs` hold, compiled.
pub fn compiled(dirs: &[PathBuf]) -> Compiled {
    let read = read_dirs(dirs)
        .expect("the seed directories read")
        .expect("the seed directories hold a set");
    Compiled::compile(read.seeds).expect("the seed set compiles")
}

/// When the tests' judges judge (unix ms): their simulated clock's start.
pub const JUDGED_AT_MS: u64 = 1_790_000_000_000;

fn judge(set: Compiled, cleaner: Arc<dyn UrlCleaner>) -> Judge {
    Judge::new(
        set,
        Limits::default(),
        cleaner,
        Clock::simulated(JUDGED_AT_MS),
    )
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
    // The base seed's conditions go with its rules.
    seeds.conditions.clear();
    seeds
}

/// A judge by [`with_rules`].
pub fn judge_with_rules(yaml: &str) -> Judge {
    judge(with_rules(yaml), Arc::new(PassThrough))
}

/// A judge by the base seed directory and, after it, one holding `files`, as a product adds its
/// own.
pub fn layered(files: &[(&str, &str)]) -> Judge {
    let base = read_dir(&base_dir());
    let extra = Dir {
        path: PathBuf::from("test"),
        files: files
            .iter()
            .map(|(name, text)| {
                let name = FILES
                    .into_iter()
                    .find(|f| f == name)
                    .unwrap_or_else(|| panic!("no seed file {name}"));
                (name, text.to_string())
            })
            .collect(),
    };
    let read = merge(&[base, extra])
        .expect("the layered seed reads")
        .expect("it holds a set");
    judge(
        Compiled::compile(read.seeds).expect("the layered seed compiles"),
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

fn read_dir(path: &Path) -> Dir {
    let docs = files::read_dir(path).expect("the seed directory reads");
    Dir::of(path.to_path_buf(), &docs)
}

fn base_seeds() -> Seeds {
    read_dirs(&[base_dir()])
        .expect("the base seed reads")
        .expect("the base seed holds a set")
        .seeds
}
