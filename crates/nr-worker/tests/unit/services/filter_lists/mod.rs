use std::collections::HashMap;

use nr_testing::sched::MemoryTimetableStore;

use super::*;

/// Texts by address; any other address fails.
struct Fake(HashMap<&'static str, &'static str>);

impl Download for Fake {
    async fn text(&self, url: &str) -> Result<String, String> {
        self.0
            .get(url)
            .map(std::string::ToString::to_string)
            .ok_or_else(|| "502 Bad Gateway".to_string())
    }
}

const A: &str = "https://lists.example/a.txt";
const B: &str = "https://lists.example/b.txt";
const GONE: &str = "https://lists.example/gone.txt";

fn s(a: &[&str]) -> Vec<String> {
    a.iter().map(std::string::ToString::to_string).collect()
}

#[tokio::test]
async fn a_round_downloads_whats_due_and_drops_what_is_no_longer_named() {
    let net = Fake([(A, "||a.example^\n")].into());
    let all = round(&net, &s(&[A, B]), &s(&[B, GONE]), &Due::All).await;
    assert_eq!(all.texts, [(A.to_string(), "||a.example^\n".to_string())]);
    assert_eq!(
        all.failed
            .iter()
            .map(|(a, _)| a.as_str())
            .collect::<Vec<_>>(),
        [B]
    );
    assert_eq!(all.dropped, s(&[GONE]));

    let only = round(
        &net,
        &s(&[A, B]),
        &s(&[]),
        &Due::Only([A.to_string()].into()),
    )
    .await;
    assert_eq!(only.texts.len(), 1);
    assert!(only.failed.is_empty());
}

#[tokio::test]
async fn a_failing_list_is_said_once_and_how_bad_it_is() {
    let down = Fake(HashMap::new());
    let up = Fake([(A, "x"), (B, "y")].into());
    let mut failing = Failing::default();
    let named = s(&[A, B]);
    // A has a copy, B none: both said, B as blocking nothing.
    let failed = round(&down, &named, &s(&[A]), &Due::All).await;
    let loud = failing.take(&BLOCK, &failed, &s(&[A]));
    assert_eq!(loud.len(), 2);
    assert!(loud[0].1.contains("previous copy is kept"), "{loud:?}");
    assert!(loud[1].1.contains("BLOCKS NOTHING"), "{loud:?}");
    // Failing again: nothing said.
    assert!(failing.take(&BLOCK, &failed, &s(&[A])).is_empty());
    // Downloaded, then failing again: said again.
    failing.take(
        &BLOCK,
        &round(&up, &named, &s(&[A]), &Due::All).await,
        &s(&[A]),
    );
    assert_eq!(failing.take(&BLOCK, &failed, &s(&[A, B])).len(), 2);
    // A notice list with no copy tells no notice.
    let loud = Failing::default().take(&NOTICE, &failed, &[]);
    assert!(loud[0].1.contains("TELLS NO NOTICE"), "{loud:?}");
}

#[test]
fn an_entry_is_kept_as_json_of_its_lists() {
    let only = Due::Only([B.to_string(), A.to_string()].into());
    assert_eq!(serde_json::to_string(&Due::All).unwrap(), "\"all\"");
    assert_eq!(
        serde_json::to_string(&only).unwrap(),
        format!("{{\"only\":[\"{A}\",\"{B}\"]}}")
    );
}

/// The lists the configuration names with no copy of their kind are set due at once.
#[tokio::test(start_paused = true)]
async fn the_lists_named_with_no_copy_are_set_due_at_once() {
    let store = nr_testing::seed::MemorySeedStore::new();
    let copy = [(A.to_string(), "x".to_string())];
    fetched::write(&store, BLOCK_LISTS, &copy, &[])
        .await
        .unwrap();
    fetched::write(
        &store,
        NOTICE_LISTS,
        &[(B.to_string(), "y".to_string())],
        &[],
    )
    .await
    .unwrap();
    let timetable = Arc::new(MemoryTimetableStore::default());
    let lists = Lists {
        of: &BLOCK,
        named: s(&[A, B, GONE]).into(),
        store: Arc::new(store),
        timetable: timetable.clone(),
        download: Arc::new(Https::new().unwrap()),
        failing: Arc::default(),
        again: Arc::new(Mutex::new(AGAIN)),
        clock: Clock::simulated(7),
    };
    lists.failing().0.insert(GONE.to_string());
    lists.missing().await.unwrap();
    let due = serde_json::to_string(&Due::Only([B.to_string()].into())).unwrap();
    assert_eq!(timetable.entries(), [(due, 7)]);
}
