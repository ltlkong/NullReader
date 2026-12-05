//! The mechanism on the in-memory store, with a kind of the tests' own.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast::error::TryRecvError;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::bus::{BusError, Heard};

/// Sets of `a.txt` and `b.txt`, merged into one line per document.
struct Lines;

impl SeedKind for Lines {
    const NAME: &'static str = "lines";
    const DOCUMENTS: &'static [&'static str] = &["a.txt", "b.txt"];
    type Merged = String;
    type Held = usize;

    fn merge(sets: &[NamedSet]) -> Result<String, String> {
        let mut merged = String::new();
        for set in sets {
            for (doc, text) in &set.docs {
                if text.contains("bad") {
                    return Err(format!("{}/{doc}: it says bad", set.name));
                }
                merged.push_str(&format!("{}/{doc}={text}\n", set.name));
            }
        }
        Ok(merged)
    }

    /// The number of lines.
    fn compile(merged: String) -> Result<usize, String> {
        if merged.contains("raw") {
            return Err("it is raw".into());
        }
        Ok(merged.lines().count())
    }
}

/// A directory of the test's own holding `docs`.
fn dir(docs: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nr-seed-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, text) in docs {
        std::fs::write(dir.join(name), text).unwrap();
    }
    dir
}

fn set_dir(name: &str, dir: &Path) -> SetDir {
    SetDir {
        name: name.into(),
        dir: dir.to_path_buf(),
    }
}

fn named(name: &str, docs: &[(&str, &str)]) -> NamedSet {
    NamedSet {
        name: name.into(),
        docs: docs
            .iter()
            .map(|(n, t)| (n.to_string(), t.to_string()))
            .collect(),
    }
}

fn sets(store: &MemorySeedStore, dirs: Vec<SetDir>) -> SeedSets<MemorySeedStore> {
    SeedSets::new(store.clone(), Lines::NAME, dirs)
}

/// Two sets, `one` then `two`, each with its directory.
fn world() -> (MemorySeedStore, SeedSets<MemorySeedStore>, PathBuf, PathBuf) {
    let store = MemorySeedStore::new();
    let one = dir(&[("a.txt", "1a"), ("b.txt", "1b")]);
    let two = dir(&[("a.txt", "2a")]);
    let seeds = sets(&store, vec![set_dir("one", &one), set_dir("two", &two)]);
    (store, seeds, one, two)
}

fn stored(store: &MemorySeedStore) -> Stored {
    store.stored(Lines::NAME)
}

/// What a reader takes of what is stored: the number of lines merged.
fn taken(store: &MemorySeedStore) -> Result<usize, String> {
    take::<Lines>(&stored(store))
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "what `try_recv` gives, compared whole"
)]
fn said(version: &str) -> Result<String, TryRecvError> {
    Ok(format!("lines\t{version}"))
}

/// An upload as the worker makes it: into the sets stored, in their order.
async fn upload(store: &MemorySeedStore, set: NamedSet) -> Result<String, UploadError> {
    super::upload(store, Lines::NAME, set).await
}

fn written(applied: Applied) -> (String, Vec<String>) {
    match applied {
        Applied::Written {
            version,
            from_files,
        } => (version, from_files),
        other @ Applied::Unchanged { .. } => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_start_with_nothing_stored_loads_the_files_and_tells_the_readers() {
    let (store, seeds, ..) = world();
    let mut heard = store.changes();
    let (version, from_files) = written(seeds.start().await.unwrap());
    assert_eq!(from_files, ["one", "two"]);
    let stored = stored(&store);
    assert_eq!(stored.order, ["one", "two"], "which is stored with them");
    assert_eq!(stored.sets["one"], r#"{"a.txt":"1a","b.txt":"1b"}"#);
    assert_eq!(stored.sets["two"], r#"{"a.txt":"2a"}"#);
    assert_eq!(stored.version.as_deref(), Some(version.as_str()));
    assert_eq!(heard.try_recv(), said(&version));
    assert_eq!(taken(&store), Ok(3), "merged in the configured order");
}

#[tokio::test]
async fn a_set_is_its_directorys_files_as_given_whatever_they_hold() {
    let store = MemorySeedStore::new();
    // A document the kind does not have, one that does not check, and a hidden file and a folder.
    let given = dir(&[("a.txt", "bad"), ("c.txt", "x"), (".hidden", "h")]);
    std::fs::create_dir_all(given.join("folder")).unwrap();
    sets(&store, vec![set_dir("one", &given)])
        .start()
        .await
        .unwrap();
    assert_eq!(
        stored(&store).sets["one"],
        r#"{"a.txt":"bad","c.txt":"x"}"#,
        "written unchecked"
    );
    // The reader refuses it, saying which set and why.
    assert_eq!(
        taken(&store).unwrap_err(),
        "one/c.txt: a lines set holds no such document; it may hold: a.txt, b.txt"
    );
}

#[tokio::test]
async fn a_start_with_the_sets_stored_reads_no_file_and_writes_nothing() {
    let (store, seeds, one, two) = world();
    seeds.start().await.unwrap();
    let before = stored(&store);
    let mut heard = store.changes();

    // The files changed, and a directory is gone: neither is looked at.
    std::fs::write(one.join("a.txt"), "changed").unwrap();
    std::fs::remove_dir_all(&two).unwrap();
    let again = seeds.start().await.unwrap();
    assert_eq!(
        again,
        Applied::Unchanged {
            version: before.version.clone()
        }
    );
    assert_eq!(stored(&store), before);
    assert_eq!(heard.try_recv(), Err(TryRecvError::Empty));
}

#[tokio::test]
async fn an_upload_replaces_one_whole_set_unchecked_and_tells_the_readers() {
    let (store, seeds, ..) = world();
    let (first, _) = written(seeds.start().await.unwrap());
    let mut heard = store.changes();

    // `one` had two documents; the upload has one: the other is gone.
    let version = upload(&store, named("one", &[("b.txt", "new")]))
        .await
        .unwrap();
    assert_ne!(version, first, "the version moves");
    let after = stored(&store);
    assert_eq!(after.sets["one"], r#"{"b.txt":"new"}"#);
    assert_eq!(after.sets["two"], r#"{"a.txt":"2a"}"#, "untouched");
    assert_eq!(heard.try_recv(), said(&version));
    assert_eq!(taken(&store), Ok(2));

    // A restart keeps the uploaded set: its files are not its content now.
    assert!(matches!(
        seeds.start().await.unwrap(),
        Applied::Unchanged { .. }
    ));
    assert_eq!(stored(&store), after);

    // What does not check is written all the same: its readers refuse it.
    let refused = upload(&store, named("two", &[("a.txt", "bad")]))
        .await
        .unwrap();
    assert_eq!(heard.try_recv(), said(&refused));
    assert_eq!(taken(&store).unwrap_err(), "two/a.txt: it says bad");
}

#[tokio::test]
async fn an_upload_of_a_set_with_no_place_changes_nothing_and_says_why() {
    let (store, seeds, ..) = world();
    // Nothing stored: no set has a place.
    let err = upload(&store, named("one", &[])).await.unwrap_err();
    assert_eq!(
        err.to_string(),
        "no lines seed set is named \"one\" here; the sets are, in their order: none"
    );
    seeds.start().await.unwrap();
    let before = stored(&store);
    let mut heard = store.changes();

    // A set that is not configured has no place in the order.
    let err = upload(&store, named("three", &[("a.txt", "x")]))
        .await
        .unwrap_err();
    assert!(matches!(err, UploadError::Unknown { .. }), "{err:?}");
    assert_eq!(
        err.to_string(),
        "no lines seed set is named \"three\" here; the sets are, in their order: one, two"
    );
    assert_eq!(stored(&store), before);
    assert_eq!(heard.try_recv(), Err(TryRecvError::Empty));
}

#[tokio::test]
async fn a_directory_that_is_not_there_is_not_loaded() {
    let store = MemorySeedStore::new();
    let nowhere = PathBuf::from("/nowhere/seed");
    let err = sets(&store, vec![set_dir("one", &nowhere)])
        .start()
        .await
        .unwrap_err();
    assert!(matches!(err, StartError::Unread(_)), "{err:?}");
    assert_eq!(err.to_string(), "seed directory /nowhere/seed is not there");
    assert_eq!(stored(&store), Stored::default());
}

#[tokio::test]
async fn the_order_is_the_configured_sets_and_a_set_left_out_is_kept() {
    let (store, both, one, two) = world();
    both.start().await.unwrap();
    upload(&store, named("two", &[("a.txt", "uploaded")]))
        .await
        .unwrap();

    // Started with `one` alone: the order is its, and readers hear.
    let alone = sets(&store, vec![set_dir("one", &one)]);
    let (_, from_files) = written(alone.start().await.unwrap());
    assert!(from_files.is_empty(), "nothing was missing");
    let after = stored(&store);
    assert_eq!(after.order, ["one"]);
    assert_eq!(taken(&store), Ok(2));
    assert_eq!(after.sets["two"], r#"{"a.txt":"uploaded"}"#, "kept");
    // A set not in the order has no place for an upload.
    let err = upload(&store, named("two", &[])).await.unwrap_err();
    assert!(matches!(err, UploadError::Unknown { .. }), "{err:?}");

    // Started with both again, in the other order.
    let both = sets(&store, vec![set_dir("two", &two), set_dir("one", &one)]);
    both.start().await.unwrap();
    assert_eq!(stored(&store).order, ["two", "one"]);
    let lines = |store: &MemorySeedStore| {
        let stored = stored(store);
        stored
            .order
            .iter()
            .map(|name| stored.sets[name].clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        lines(&store),
        [r#"{"a.txt":"uploaded"}"#, r#"{"a.txt":"1a","b.txt":"1b"}"#]
    );
    upload(&store, named("one", &[("a.txt", "1c")]))
        .await
        .unwrap();
    assert_eq!(
        lines(&store),
        [r#"{"a.txt":"uploaded"}"#, r#"{"a.txt":"1c"}"#]
    );
}

#[tokio::test]
async fn of_workers_starting_together_one_writes() {
    let (store, seeds, ..) = world();
    let mut heard = store.changes();
    let starts = futures::future::join_all((0..8).map(|_| {
        let seeds = seeds.clone();
        async move { seeds.start().await.unwrap() }
    }))
    .await;
    let wrote = starts
        .iter()
        .filter(|a| matches!(a, Applied::Written { .. }))
        .count();
    assert_eq!(wrote, 1, "{starts:?}");
    assert!(heard.try_recv().is_ok());
    assert_eq!(heard.try_recv(), Err(TryRecvError::Empty), "told once");
}

#[tokio::test]
async fn a_swap_planned_on_what_another_writer_changed_is_not_taken() {
    let (store, seeds, ..) = world();
    let (first, _) = written(seeds.start().await.unwrap());
    let second = upload(&store, named("two", &[])).await.unwrap();
    let stale = [("one".to_string(), "{}".to_string())];
    let swap = |read_at: Option<String>| {
        let store = store.clone();
        let stale = stale.clone();
        async move {
            let swap = Swap {
                read_at: read_at.as_deref(),
                order: None,
                write: &stale,
                drop: &[],
                version: "v",
            };
            store.swap("lines", &swap).await.unwrap()
        }
    };
    assert!(!swap(Some(first)).await);
    assert!(!swap(None).await);
    assert_eq!(stored(&store).version.as_deref(), Some(second.as_str()));
    assert!(swap(Some(second)).await);
    assert_eq!(stored(&store).sets["one"], "{}");
    let (version, mut names) = store.names("lines").await.unwrap();
    names.sort();
    assert_eq!(
        (version.as_deref(), names),
        (Some("v"), vec!["one".to_string(), "two".to_string()])
    );
    // Kinds are apart.
    assert_eq!(store.stored("other"), Stored::default());
}

#[test]
fn configured_sets_have_valid_names_written_once() {
    let at = |name: &str| set_dir(name, Path::new("x"));
    assert!(check_sets(&[at("base"), at("more-2_x")]).is_ok());
    assert_eq!(check_sets(&[]).unwrap_err(), "must list at least one set");
    for bad in ["", "Base", "a/b", "a.b", &"x".repeat(65)] {
        assert!(check_sets(&[at(bad)]).is_err(), "{bad:?}");
    }
    assert_eq!(
        check_sets(&[at("base"), at("base")]).unwrap_err(),
        "set name \"base\" is written twice"
    );
}

#[tokio::test]
async fn a_listing_is_the_sets_as_stored_in_their_order() {
    let (store, seeds, ..) = world();
    assert_eq!(SetsListed::of(&stored(&store)).unwrap(), None);
    let (version, _) = written(seeds.start().await.unwrap());
    let listed = SetsListed::of(&stored(&store)).unwrap().unwrap();
    assert_eq!(listed.version, version);
    let names: Vec<&str> = listed.sets.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["one", "two"]);
    assert_eq!(listed.sets[1].files, named("two", &[("a.txt", "2a")]).docs);
}

#[tokio::test]
async fn a_reader_does_not_start_without_sets_that_check() {
    let store = MemorySeedStore::new();
    let err = load::<Lines>(&store).await.unwrap_err().to_string();
    assert!(
        err.contains("no lines seed set in the store") && err.contains("worker.seeds.lines"),
        "{err}"
    );
    let raw = dir(&[("a.txt", "raw")]);
    sets(&store, vec![set_dir("one", &raw)])
        .start()
        .await
        .unwrap();
    let err = load::<Lines>(&store).await.unwrap_err().to_string();
    assert_eq!(err, "the lines seed sets do not check: it is raw");
}

/// What a holder put, in order.
type Put = Arc<Mutex<Vec<usize>>>;

fn holder(
    store: &MemorySeedStore,
    version: Option<String>,
) -> (HeldSet<Lines, MemorySeedStore>, Put) {
    let put = Put::default();
    let into = put.clone();
    let holder = HeldSet::new(store.clone(), version, move |n| {
        into.lock().unwrap().push(n);
    });
    (holder, put)
}

#[tokio::test]
async fn a_holder_takes_new_sets_and_keeps_its_own_when_they_do_not_check() {
    let (store, seeds, ..) = world();
    seeds.start().await.unwrap();
    let (n, version) = load::<Lines>(&store).await.unwrap();
    assert_eq!(n, 3);
    let (mut holder, put) = holder(&store, version);

    // The same stamp: nothing is taken.
    holder.take().await;
    assert!(put.lock().unwrap().is_empty());

    upload(&store, named("two", &[])).await.unwrap();
    holder.take().await;
    assert_eq!(*put.lock().unwrap(), [2]);

    // Refused until they change again.
    for refused in [("a.txt", "raw"), ("a.txt", "bad"), ("c.txt", "x")] {
        let refused = upload(&store, named("two", &[refused])).await.unwrap();
        holder.take().await;
        assert_eq!(*put.lock().unwrap(), [2]);
        assert_eq!(holder.version(), Some(refused.as_str()));
        holder.take().await;
    }
    upload(&store, named("two", &[("a.txt", "x")]))
        .await
        .unwrap();
    holder.take().await;
    assert_eq!(*put.lock().unwrap(), [2, 3]);
}

/// A store that cannot be reached.
struct Unreached;

#[async_trait::async_trait]
impl SeedStore for Unreached {
    async fn read(&self, _: &str) -> Result<Stored, BusError> {
        Err(BusError::Unreached("connection refused".into()))
    }

    async fn names(&self, _: &str) -> Result<(Option<String>, Vec<String>), BusError> {
        Err(BusError::Unreached("connection refused".into()))
    }

    async fn sets(
        &self,
        _: &str,
        _: &[String],
    ) -> Result<(Option<String>, Vec<Option<String>>), BusError> {
        Err(BusError::Unreached("connection refused".into()))
    }

    async fn swap(&self, _: &str, _: &Swap<'_>) -> Result<bool, BusError> {
        Err(BusError::Unreached("connection refused".into()))
    }

    fn follow(&self, _: CancellationToken, _: crate::bus::Hear<String>) {}
}

#[tokio::test]
async fn a_holder_that_reads_no_new_set_says_so_as_an_error_and_keeps_its_own() {
    let errors = nr_testing::logs::errors();
    // None stored: the store lost what the holder read.
    let (mut emptied, put) = holder(&MemorySeedStore::new(), Some("1".into()));
    emptied.take().await;
    assert!(put.lock().unwrap().is_empty());
    assert_eq!(
        emptied.version(),
        Some("1"),
        "read again at the next change"
    );
    assert!(
        errors.said(&["seed set: none stored", "kind=lines"]),
        "{:?}",
        errors.lines()
    );

    // The store not read.
    let mut unread = HeldSet::<Lines, _>::new(Unreached, Some("1".into()), |_| {
        panic!("nothing new was read")
    });
    unread.take().await;
    assert_eq!(unread.version(), Some("1"));
    assert!(
        errors.said(&[
            "the store was not read",
            "error=the store was not reached: connection refused"
        ]),
        "{:?}",
        errors.lines()
    );

    // Sets that do not check are not taken, and said so with the set.
    let (store, seeds, ..) = world();
    seeds.start().await.unwrap();
    let (_, version) = load::<Lines>(&store).await.unwrap();
    let (mut holder, put) = holder(&store, version);
    upload(&store, named("two", &[("a.txt", "bad")]))
        .await
        .unwrap();
    holder.take().await;
    assert!(put.lock().unwrap().is_empty());
    assert!(
        errors.said(&["does not check: not taken", "error=two/a.txt: it says bad"]),
        "{:?}",
        errors.lines()
    );
}

/// A taker that counts its takes.
struct Counting(&'static [&'static str], Arc<Mutex<usize>>);

#[async_trait::async_trait]
impl Take for Counting {
    fn kinds(&self) -> &[&'static str] {
        self.0
    }

    async fn take(&mut self) {
        *self.1.lock().unwrap() += 1;
    }
}

/// Let the takers' tasks run until they wait again.
async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_change_reaches_the_takers_of_its_kind_when_heard_and_nothing_polls() {
    let (store, seeds, ..) = world();
    seeds.start().await.unwrap();
    let (_, version) = load::<Lines>(&store).await.unwrap();
    let (holder, put) = holder(&store, version);
    let (others, both) = (Arc::new(Mutex::new(0)), Arc::new(Mutex::new(0)));
    let takers: Vec<Box<dyn Take>> = vec![
        Box::new(holder),
        Box::new(Counting(&["other"], others.clone())),
        Box::new(Counting(&["lines", "other"], both.clone())),
    ];
    let shutdown = CancellationToken::new();
    follow(&store, takers, shutdown.clone()).await;
    let counts = || (*others.lock().unwrap(), *both.lock().unwrap());
    assert_eq!(counts(), (1, 1), "every taker took what is stored");

    // However long nothing is written, nothing is read: nothing polls.
    tokio::time::advance(std::time::Duration::from_hours(24)).await;
    settle().await;
    assert_eq!(counts(), (1, 1));
    assert!(put.lock().unwrap().is_empty(), "the same stamp");

    // A set is uploaded: its kind's takers take it.
    upload(&store, named("two", &[])).await.unwrap();
    settle().await;
    assert_eq!(*put.lock().unwrap(), [2]);
    assert_eq!(counts(), (1, 2), "only the takers of its kind");

    // Another kind's change; a lost subscription reads nothing; one made again has every taker
    // take.
    store.tell(Heard::Change("other".into()));
    store.tell(Heard::Lost);
    settle().await;
    assert_eq!(counts(), (2, 3));
    store.tell(Heard::Subscribed);
    settle().await;
    assert_eq!(counts(), (3, 4));
    assert_eq!(
        *put.lock().unwrap(),
        [2],
        "the same stamp is not taken again"
    );
    shutdown.cancel();
}
