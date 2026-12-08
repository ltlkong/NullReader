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
        clock: nr_shared::time::Clock::simulated(0),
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
    assert_eq!(elsewhere.country(), Some(Country::from_static("US")));
    assert_eq!(
        through("DE", serde_json::Value::Null).country(),
        Some(Country::from_static("DE"))
    );
}

#[test]
fn the_page_opened_once_a_judgement_of_it_opened_it() {
    use crate::judge::judges::judgement;
    use nr_shared::model::Means;

    let notes = EngineNotes::default();
    notes.judged(1, Some(&judgement(Means::Challenged, None, None)));
    assert!(!notes.noted().page_opened, "a check before the page");
    notes.judged(1, Some(&judgement(Means::Incomplete, None, None)));
    assert!(notes.noted().page_opened, "come without all its content");
    notes.judged(1, Some(&judgement(Means::Blocked, None, None)));
    let noted = notes.noted();
    assert!(noted.page_opened, "what met it after does not shut it");
    assert_eq!(noted.verdict().and_then(|v| v.means), Some(Means::Blocked));
}

#[test]
fn the_page_opened_by_the_document_the_step_ends_on() {
    use crate::judge::judges::judgement;
    use nr_shared::model::Means;

    // A light step: its document fetched, its first, a shell, judged before its render shows it,
    // then drawn.
    let notes = EngineNotes::default();
    notes.judged(1, Some(&judgement(Means::Incomplete, None, None)));
    notes.shows(1);
    assert!(
        notes.noted().page_opened,
        "its render shows the document fetched"
    );
    notes.judged(1, Some(&judgement(Means::Challenged, None, None)));
    assert!(
        notes.noted().page_opened,
        "a check met in the same document after it opened"
    );
    // Its script goes to another document, which the site sends to its check page.
    notes.shows(2);
    assert!(!notes.noted().page_opened, "a new document starts it again");
    notes.judged(2, Some(&judgement(Means::Blocked, None, None)));
    notes.shows(2);
    let noted = notes.noted();
    assert_eq!((noted.document, noted.page_opened), (2, false));

    // A browser's page turned away at its first document, which goes on to one that opens.
    let notes = EngineNotes::default();
    notes.shows(1);
    notes.judged(1, Some(&judgement(Means::Challenged, None, None)));
    assert!(!notes.noted().page_opened);
    notes.judged(2, None);
    assert!(notes.noted().page_opened, "the document it ended on opened");
}

/// Owner, 2026-12-08: a step whose page met a check in one document and opened in a later one got
/// past that check, which its record names, whether a vendor is judged for it or not (a consent
/// wall, a market choice: an earned session passed those too); a check met in the document the page
/// opened in is none.
#[test]
fn a_page_that_opened_after_a_document_that_showed_a_check_got_past_it() {
    use crate::judge::judges::judgement;
    use nr_shared::model::{CheckId, Means};

    let check = || {
        judgement(
            Means::Challenged,
            Some("passes-by-itself"),
            Some("vendor-a"),
        )
    };
    // A browser's first document is a check its reply shows as it commits, passed by itself; the
    // page opens in the document the check goes on to.
    let notes = EngineNotes::default();
    notes.judged(1, Some(&check()));
    notes.judged(2, Some(&judgement(Means::Incomplete, None, None)));
    let noted = notes.noted();
    assert!(noted.page_opened);
    assert_eq!(
        noted.passed_check,
        Some(CheckId::from_static("passes-by-itself"))
    );

    // A check met in the document the page opened in, before or after it opened, is none: a light
    // step's render, a consent notice drawn over its page and answered there.
    let notes = EngineNotes::default();
    notes.judged(1, None);
    notes.judged(1, Some(&check()));
    notes.judged(1, None);
    assert_eq!(notes.noted().passed_check, None);
    let notes = EngineNotes::default();
    notes.judged(1, Some(&check()));
    notes.judged(1, None);
    assert_eq!(notes.noted().passed_check, None);

    // A page that never opened after its check got past none, nor did a page no check met.
    let notes = EngineNotes::default();
    notes.judged(1, Some(&check()));
    notes.judged(2, Some(&judgement(Means::Blocked, None, None)));
    assert_eq!(notes.noted().passed_check, None);
    let notes = EngineNotes::default();
    notes.judged(1, Some(&judgement(Means::Incomplete, None, None)));
    notes.judged(2, None);
    assert_eq!(notes.noted().passed_check, None);

    // A check no vendor is judged for counts the same: a consent wall answered by its program, the
    // page opening in the document it goes on to.
    let notes = EngineNotes::default();
    notes.judged(
        1,
        Some(&judgement(Means::Challenged, Some("consent"), None)),
    );
    notes.judged(2, None);
    let noted = notes.noted();
    assert!(noted.page_opened);
    assert_eq!(noted.passed_check, Some(CheckId::from_static("consent")));
}

/// Its document parsed wakes whoever waits for it, and one that asks after at once; its document
/// come (its reply's head, its page's commit) is not its document parsed (owner, 2026-12-08).
#[tokio::test(start_paused = true)]
async fn the_document_parsed_wakes_who_waits_on_it_and_one_that_asks_after() {
    let notes = EngineNotes::default();
    let waiting = tokio::spawn({
        let notes = notes.clone();
        async move { notes.reached(Signal::DocumentParsed).await }
    });
    tokio::task::yield_now().await;
    notes.document_came();
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished(), "its document came, not parsed yet");
    assert_eq!(notes.noted().document_parsed, None);
    tokio::time::advance(Duration::from_millis(700)).await;
    let parsed_at = Instant::now();
    notes.document_parsed();
    waiting.await.unwrap();
    // Told once: the first parse is the step's.
    tokio::time::advance(Duration::from_millis(300)).await;
    notes.document_parsed();
    let noted = notes.noted();
    assert_eq!(noted.document_parsed, Some(parsed_at));
    assert!(noted.document_came);
    // Asked once it was parsed: at once.
    notes.reached(Signal::DocumentParsed).await;
}

/// A document parsed came: the step no longer stands at its exit.
#[test]
fn a_document_parsed_came() {
    let notes = EngineNotes::default();
    let _opening = notes.opening_way();
    assert!(notes.noted().at_exit());
    notes.document_parsed();
    assert!(!notes.noted().at_exit());
    assert!(notes.noted().document_came);
}
