use super::*;

/// A step for `country` through `proxy` (JSON, or none).
fn through(country: &str, proxy: serde_json::Value) -> FetchContext {
    let job: ScrapeJob = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole",
        "url": "https://a.example/", "site": {"origin": "https://a.example", "template": null},
        "country": country, "proxy": proxy, "route": {"state": "new"}, "capture_session": false, "actions": [],
        "deadline_at_ms": 0, "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    FetchContext {
        job,
        session: None,
        claimed_at_ms: 0,
        files: Vec::new(),
        deadline: Instant::now(),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

#[test]
fn the_country_is_the_tasks_whatever_the_exits() {
    // A US task out through the only exit, seen in Canada.
    let elsewhere = through(
        "US",
        serde_json::json!({
            "id": "isp1", "kind": "isp", "url": "http://p:1", "market": "CA",
            "place": {"country": "CA", "timezone": "America/Toronto"}
        }),
    );
    assert_eq!(elsewhere.country(), "US");
    assert_eq!(through("DE", serde_json::Value::Null).country(), "DE");
}

#[test]
fn the_page_opened_once_a_judgement_of_it_opened_it() {
    use crate::judge::judges::judgement;
    use nr_shared::model::Means;

    let notes = EngineNotes::default();
    notes.judged(Some(&judgement(Means::Challenged, None, None)));
    assert!(!notes.noted().page_opened, "a check before the page");
    notes.judged(Some(&judgement(Means::Incomplete, None, None)));
    assert!(notes.noted().page_opened, "come without all its content");
    notes.judged(Some(&judgement(Means::Blocked, None, None)));
    let noted = notes.noted();
    assert!(noted.page_opened, "what met it after does not shut it");
    assert_eq!(noted.verdict.and_then(|v| v.means), Some(Means::Blocked));
}

#[test]
fn the_page_opened_by_the_document_the_step_ends_on() {
    use crate::judge::judges::judgement;
    use nr_shared::model::Means;

    // A light step: its document fetched, a shell, judged before its render shows it, then drawn.
    let notes = EngineNotes::default();
    notes.judged(Some(&judgement(Means::Incomplete, None, None)));
    notes.shows(1);
    assert!(
        notes.noted().page_opened,
        "its render shows the document fetched"
    );
    notes.judged(Some(&judgement(Means::Challenged, None, None)));
    assert!(
        notes.noted().page_opened,
        "a check met in the same document after it opened"
    );
    // Its script goes to another document, which the site sends to its check page.
    notes.shows(2);
    assert!(!notes.noted().page_opened, "a new document starts it again");
    notes.judged(Some(&judgement(Means::Blocked, None, None)));
    notes.shows(2);
    let noted = notes.noted();
    assert_eq!((noted.document, noted.page_opened), (2, false));

    // A browser's page turned away at its first document, which goes on to one that opens.
    let notes = EngineNotes::default();
    notes.shows(1);
    notes.judged(Some(&judgement(Means::Challenged, None, None)));
    assert!(!notes.noted().page_opened);
    notes.shows(2);
    notes.judged(None);
    assert!(notes.noted().page_opened, "the document it ended on opened");
}

#[tokio::test]
async fn the_document_wakes_who_waits_on_it_and_one_that_asks_after() {
    let notes = EngineNotes::default();
    let waiting = tokio::spawn({
        let notes = notes.clone();
        async move { notes.document().await }
    });
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished(), "nothing came yet");
    notes.document_came();
    waiting.await.unwrap();
    assert!(notes.noted().document_came);
    // Asked once it came: at once.
    notes.document().await;
}
