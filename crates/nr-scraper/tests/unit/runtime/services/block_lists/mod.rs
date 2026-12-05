//! The judge's seed and the block lists as a scraper holds them, on the in-memory store.

use std::sync::Arc;

use crate::judge::Judge;
use crate::judge::Limits;
use crate::judge::seed::JudgeSeed;
use nr_shared::seed::fetched::BLOCK_LISTS;
use nr_shared::seed::{
    HeldSet, NamedSet, SeedKind, SeedSets, SeedStore, SetDir, Take, fetched, load, upload,
};
use nr_shared::time::Clock;
use nr_testing::seed::MemorySeedStore;
use nr_testing::site::PassThrough;

use super::*;

/// A block list's address, made up.
const A: &str = "https://lists.example/a.txt";

/// The worker's side: the judge's sets (the base one and an empty one after it), loaded into
/// `store`.
async fn worker(store: &MemorySeedStore) {
    let more = std::env::temp_dir().join(format!(
        "nr-block-lists-upload-{}",
        nr_shared::seed::new_version()
    ));
    std::fs::create_dir_all(&more).unwrap();
    let dirs = [("base", crate::judge::judges::base_dir()), ("more", more)]
        .map(|(name, dir)| SetDir {
            name: name.into(),
            dir,
        })
        .to_vec();
    let sets = SeedSets::new(store.clone(), JudgeSeed::NAME, dirs);
    sets.start().await.unwrap();
}

fn rules(yaml: &str) -> NamedSet {
    NamedSet {
        name: "more".into(),
        docs: [("rules.yaml".to_string(), yaml.to_string())].into(),
    }
}

#[tokio::test]
async fn a_scraper_does_not_start_without_the_judges_set() {
    let err = load::<JudgeSeed>(&MemorySeedStore::new())
        .await
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("no judge seed set") && err.contains("worker.seeds.judge"),
        "{err}"
    );
}

#[tokio::test]
async fn an_uploaded_set_reaches_a_running_scrapers_judge_and_one_that_does_not_check_is_refused_there()
 {
    let store = MemorySeedStore::new();
    worker(&store).await;

    // The scraper's side: started on the merged set, holding it.
    let (set, version) = load::<JudgeSeed>(&store).await.unwrap();
    let judge = Judge::new(
        set,
        Limits::default(),
        Arc::new(PassThrough),
        Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    );
    let into = judge.clone();
    let mut holder: HeldSet<JudgeSeed, _> =
        HeldSet::new(store.clone(), version, move |set| into.replace(set));
    let at_start = judge.set().len();

    let rule = "- id: uploaded\n  means: refused\n  when: [status: 403]\n";
    upload(&store, JudgeSeed::NAME, rules(rule)).await.unwrap();
    holder.take().await;
    assert_eq!(judge.set().len(), at_start + 1);

    // An upload that does not check is written as given.
    let in_use = judge.set();
    let bad = "- id: bad\n  means: refused\n  when: [{ fact: title, at_least: 1 }]\n";
    upload(&store, JudgeSeed::NAME, rules(bad)).await.unwrap();
    let why = nr_shared::seed::take::<JudgeSeed>(&store.read(JudgeSeed::NAME).await.unwrap())
        .expect_err("refused");
    assert!(
        why.starts_with("more/rules.yaml: item 1 (id \"bad\"): "),
        "{why}"
    );
    holder.take().await;
    assert!(Arc::ptr_eq(&in_use, &judge.set()));
}

#[tokio::test]
async fn the_lists_held_are_compiled_when_their_stamp_changes_and_none_blocks_nothing() {
    let store = MemorySeedStore::new();
    worker(&store).await;
    let (set, _) = load::<JudgeSeed>(&store).await.unwrap();
    let judge = Judge::new(
        set,
        Limits::default(),
        Arc::new(PassThrough),
        Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    );
    let page = url::Url::parse("https://shop.example/").unwrap();
    let blocked = |judge: &Judge| {
        judge.interception().of(
            &url::Url::parse("https://ads.example/a.js").unwrap(),
            Some(&page),
            crate::judge::Destination::Script,
        ) == crate::judge::Listing::Named {
            own_rule: false,
            other_site: true,
        }
    };

    // None in Valkey: nothing blocked by a list, and no start refused.
    let mut lists = hold(store.clone(), judge.clone()).await;
    assert!(judge.block_lists().compiled().is_empty());
    assert!(!blocked(&judge));

    // A list the worker downloaded: it blocks.
    let text = (A.to_string(), "||ads.example^\n".to_string());
    fetched::write(&store, BLOCK_LISTS, &[text], &[])
        .await
        .unwrap();
    lists.take().await;
    assert_eq!(judge.block_lists().compiled(), [A.to_string()]);
    assert!(blocked(&judge));

    // The same stamp: not compiled again.
    let before = judge.block_lists();
    lists.take().await;
    assert!(Arc::ptr_eq(&before, &judge.block_lists()));
}
