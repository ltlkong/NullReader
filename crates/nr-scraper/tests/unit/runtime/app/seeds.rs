//! The judge's set and the action programs taken together by a running scraper, on the in-memory
//! store.

use std::path::PathBuf;
use std::sync::Arc;

use crate::judge::Limits;
use nr_shared::seed::{Held, NamedSet, SeedSets, SetDir, upload};
use nr_shared::time::Clock;
use nr_testing::seed::MemorySeedStore;
use nr_testing::site::PassThrough;

use super::*;

/// An empty directory of its own, for a set the test uploads to later.
fn empty_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "nr-judge-and-programs-{}",
        nr_shared::seed::new_version()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// The worker's side: `kind`'s base set (`seed/scraper/<kind>`) and an empty one after it, `more`.
async fn worker(store: &MemorySeedStore, kind: &'static str) {
    let base = crate::judge::judges::base_dir()
        .parent()
        .unwrap()
        .join(kind);
    let dirs = [("base", base), ("more", empty_dir())]
        .map(|(name, dir)| SetDir {
            name: name.into(),
            dir,
        })
        .to_vec();
    SeedSets::new(store.clone(), kind, dirs)
        .start()
        .await
        .unwrap();
}

/// The set `more` of one document.
fn more(document: &str, yaml: &str) -> NamedSet {
    NamedSet {
        name: "more".into(),
        files: [(document.to_string(), yaml.to_string())].into(),
    }
}

/// The set `more` with no document.
fn none() -> NamedSet {
    NamedSet {
        name: "more".into(),
        files: std::collections::BTreeMap::default(),
    }
}

const ON_FOO: &str =
    "- id: more-foo\n  on: { check: foo }\n  steps:\n    - { type: click, selector: '#go' }\n";

const FOO: &str = "- id: foo\n  passes: by-acting\n";

#[tokio::test]
async fn sets_refused_as_they_name_each_other_wrong_are_taken_once_the_other_kinds_change_makes_them_check()
 {
    let store = MemorySeedStore::new();
    worker(&store, JudgeSeed::NAME).await;
    worker(&store, ActionSeed::NAME).await;
    let (set, judge_version) = Held::<JudgeSeed>::load(&store).await.unwrap();
    let judge = Judge::new(
        set,
        Limits::default(),
        Arc::new(PassThrough),
        Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    );
    let (programs, programs_version) = Programs::load(&store).await.unwrap();
    let at_start = programs.now().len();
    let mut taker = JudgeAndPrograms::new(
        store.clone(),
        (judge.clone(), judge_version),
        (programs.clone(), programs_version),
        Solvers::none(),
    );

    // A program on a kind of check the judge's set does not declare yet: refused.
    upload(&store, ActionSeed::NAME, more("consent.yaml", ON_FOO))
        .await
        .unwrap();
    taker.take().await;
    assert_eq!(programs.now().len(), at_start);
    // The judge's set declaring it: both are taken.
    upload(&store, JudgeSeed::NAME, more("checks.yaml", FOO))
        .await
        .unwrap();
    taker.take().await;
    assert!(judge.set().declares_check("foo"));
    assert_eq!(programs.now().len(), at_start + 1);

    // The judge's set no longer declaring it while a program is on it: refused.
    upload(&store, JudgeSeed::NAME, none()).await.unwrap();
    taker.take().await;
    assert!(judge.set().declares_check("foo"));
    // The programs leaving it: both are taken.
    upload(&store, ActionSeed::NAME, none()).await.unwrap();
    taker.take().await;
    assert!(!judge.set().declares_check("foo"));
    assert_eq!(programs.now().len(), at_start);

    // Nothing changed: nothing is taken.
    let in_use = judge.set();
    taker.take().await;
    assert!(Arc::ptr_eq(&in_use, &judge.set()));
}
