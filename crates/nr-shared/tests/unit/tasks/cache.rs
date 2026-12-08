use crate::model::made_up_formats::{DOC, PAGE, PICTURE, SHEET, TEXT_A, TEXT_B};
use crate::model::{
    Artifact, CrawlSpec, FailureReason, MapSpec, Reach, SitemapUse, StoredDocument, Verdict,
};
use crate::model::{Plan, Step};
use crate::producer::Conversion;
use crate::tasks::TaskSnapshot;

use super::*;

/// A scrape of `https://a.example/p` in `US`, asking for text-a, with one action.
fn scrape() -> TaskSpec {
    let mut spec = super::super::items::sample::spec(30_000);
    spec.actions = vec![Action::Click {
        selector: "#more".into(),
        optional: false,
    }];
    spec
}

fn key(spec: &TaskSpec) -> String {
    cache_key(spec).expect("a scrape has a key")
}

#[test]
fn the_same_page_has_the_same_key_whatever_formats_selectors_or_time_it_asks() {
    let first = scrape();
    let mut second = scrape();
    second.id = TaskId::from_u128(8);
    second.formats = vec![TEXT_B.format, DOC.format];
    second.selectors.insert(
        "title".into(),
        crate::model::Selector {
            css: Some("h1".into()),
            xpath: None,
            attribute: None,
            html: false,
            all: false,
            capture: None,
        },
    );
    second.deadline_at_ms = 90_000;
    second.max_age_ms = 60_000;
    second.original_url = Some("https://a.example/p?utm_source=x".into());
    assert_eq!(key(&first), key(&second));
}

#[test]
fn another_url_country_or_action_is_another_page() {
    let base = key(&scrape());
    let mut url = scrape();
    url.url = Some("https://a.example/q".into());
    let mut country = scrape();
    country.country = Country::from_static("GB");
    let mut actions = scrape();
    actions.actions.push(Action::Wait { ms: 10 });
    let mut reordered = scrape();
    reordered.actions.insert(0, Action::Wait { ms: 10 });
    let keys = [&url, &country, &actions, &reordered].map(key);
    for k in &keys {
        assert_ne!(*k, base);
    }
    assert_ne!(keys[2], keys[3], "actions in their order");
}

#[test]
fn only_a_scrape_has_a_key() {
    let reach = Reach {
        under: None,
        include_subdomains: false,
        sitemap: SitemapUse::Include,
    };
    let crawl = TaskSpec {
        type_spec: TaskTypeSpec::Crawl(CrawlSpec {
            limit: 10,
            max_depth: 2,
            include: Vec::new(),
            exclude: Vec::new(),
            reach: reach.clone(),
            ignore_robots: false,
        }),
        ..scrape()
    };
    let map = TaskSpec {
        type_spec: TaskTypeSpec::Map(MapSpec {
            limit: 10,
            search: None,
            reach,
        }),
        ..scrape()
    };
    assert_eq!(cache_key(&crawl), None);
    assert_eq!(cache_key(&map), None);
}

/// The kind's own share `own`, and parser-a's share of a page-a document `parsed`.
fn work(own: Vec<Format>, parsed: Vec<Format>) -> Assignment {
    Assignment {
        own,
        conversions: if parsed.is_empty() {
            Vec::new()
        } else {
            vec![Conversion {
                parser: "parser-a".into(),
                content: PAGE,
                formats: parsed,
            }]
        },
    }
}

fn holds(formats: Vec<Format>, document: Option<ContentKind>) -> Holds {
    Holds {
        formats,
        document,
        sheets: false,
    }
}

#[test]
fn a_step_serves_what_it_holds_its_own_formats_and_a_document_the_parses_read() {
    let all = holds(vec![DOC.format, PICTURE.format], Some(PAGE));
    assert!(all.serves(&work(vec![DOC.format], vec![TEXT_A.format]), false));
    assert!(all.serves(&work(vec![PICTURE.format], Vec::new()), false));
    assert!(all.serves(&work(Vec::new(), vec![TEXT_A.format, TEXT_B.format]), false));

    let no_picture = holds(vec![DOC.format], Some(PAGE));
    assert!(!no_picture.serves(&work(vec![PICTURE.format], Vec::new()), false));

    let no_document = holds(vec![DOC.format], None);
    assert!(no_document.serves(&work(vec![DOC.format], Vec::new()), false));
    assert!(!no_document.serves(&work(vec![DOC.format], vec![TEXT_A.format]), false));

    // A document of a kind the parses do not read leaves the format unmade.
    let sheet = holds(Vec::new(), Some(SHEET));
    assert!(!sheet.serves(&work(Vec::new(), vec![TEXT_A.format]), false));
}

#[test]
fn a_parse_that_reads_how_the_page_looks_needs_a_step_that_read_its_style_sheets() {
    let parsed = work(Vec::new(), vec![TEXT_A.format]);
    let unread = holds(Vec::new(), Some(PAGE));
    assert!(unread.serves(&parsed, false));
    assert!(!unread.serves(&parsed, true), "no sheets read: its looks are a bare page's");

    let read = Holds {
        sheets: true,
        ..unread
    };
    assert!(read.serves(&parsed, true));
    assert!(read.serves(&parsed, false));
}

#[test]
fn what_a_step_holds_is_named_as_a_row_keeps_it_and_read_back() {
    let h = holds(vec![DOC.format, PICTURE.format], Some(PAGE));
    let names = h.names();
    assert_eq!(names, ["doc-a", "picture-a", "document:page-a"]);
    assert_eq!(Holds::of_names(&names).unwrap(), h);
    let read = Holds { sheets: true, ..h };
    let names = read.names();
    assert_eq!(names, ["doc-a", "picture-a", "document:page-a", "sheets:"]);
    assert_eq!(Holds::of_names(&names).unwrap(), read);
    assert_eq!(Holds::of_names(&[]).unwrap(), Holds::default());
    assert!(Holds::of_names(&["document:".into()]).is_err());
}

fn artifact(format: Format, key: &str) -> Artifact {
    Artifact {
        format,
        storage_key: key.into(),
        size: 1,
        content_type: "text/plain".into(),
    }
}

fn document() -> StoredDocument {
    StoredDocument {
        sheets: Vec::new(),
        content: PAGE,
        storage_key: "a/1/t/0/document.html".into(),
        size: 9,
        charset: Some("utf-8".into()),
        snapshots: Vec::new(),
    }
}

/// The record of step 0 of task 7, claimed at 1,000: a whole page, its doc-a and picture-a, and its
/// document.
fn fetched_record() -> StepRecord {
    let mut o: StepRecord = serde_json::from_value(serde_json::json!({
        "task_id": TaskId::from_u128(7), "step_id": 0, "kind": "light-a",
        "url": "https://a.example/p", "site": {"origin": "https://a.example", "template": null},
        "proxy_id": "p-1", "state": "new", "http_status": 200, "failure": null,
        "timings": {"ttfb_ms": 5, "fetch_ms": 10, "total_ms": 20}, "bytes": 9,
        "traffic_bytes": 40, "claimed_at_ms": 1_000, "session_captured": null,
    }))
    .unwrap();
    o.verdict = Some(Verdict::whole());
    o.artifacts = vec![
        artifact(DOC.format, "a/1/t/0/doc-a.html"),
        artifact(PICTURE.format, "a/1/t/0/picture-a.png"),
    ];
    o.document = Some(document());
    o
}

fn success() -> TaskResult {
    TaskResult::Success {
        task_id: TaskId::from_u128(7),
        total_ms: 30,
        artifacts: Vec::new(),
        scraper: None,
        pages: Vec::new(),
        not_made: Vec::new(),
        results: Vec::new(),
        served_from: None,
    }
}

fn won(record: StepRecord) -> TaskSnapshot {
    TaskSnapshot {
        spec: scrape(),
        status: None,
        plan: None,
        planned: 1,
        ends: 1,
        result: None,
        attempts: vec![record],
        given_up: Vec::new(),
        late: None,
        winner: Some(0),
        parses: Vec::new(),
        deadline_passed: false,
        traffic_bytes: 0,
        child_ends: Vec::new(),
        parent_state: None,
    }
}

#[test]
fn a_task_that_fetched_its_page_itself_says_so_in_its_row() {
    let f = fetched(&won(fetched_record()), &success()).expect("fetched");
    assert_eq!(f.key, key(&scrape()));
    assert_eq!((f.step, f.fetched_at_ms), (0, 1_000));
    assert_eq!(f.holds, holds(vec![DOC.format, PICTURE.format], Some(PAGE)));
}

#[test]
fn a_row_says_its_step_read_its_style_sheets_when_its_plan_had_it_read_them() {
    let mut task = won(fetched_record());
    task.plan = Some(Plan {
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: None,
        },
        steps: vec![Step {
            sheets: true,
            id: 0,
            scraper: crate::model::made_up_kinds::light_a(),
            class: crate::model::EngineClass::Light,
            late_after_ms: None,
            exit_late_after_ms: None,
            proxy: None,
            route: crate::model::Route::New,
            capture_session: false,
            timeout_ms: 1_000,
            offered_at_ms: 0,
            work: Assignment::default(),
        }],
        heard: Vec::new(),
        late: None,
        planned_at_ms: 0,
        notes: Vec::new(),
        site_actions: None,
    });
    let f = fetched(&task, &success()).expect("fetched");
    assert!(f.holds.sheets);
}

#[test]
fn a_failure_or_a_page_served_from_the_cache_says_nothing() {
    let failed = TaskResult::Failed {
        task_id: TaskId::from_u128(7),
        total_ms: 30,
        cause: Failure::new(FailureReason::Timeout, "late"),
        ended: crate::model::TaskEnd::Deadline,
        results: Vec::new(),
    };
    assert_eq!(fetched(&won(fetched_record()), &failed), None);

    let mut served = fetched_record();
    served.served_from = Some(ServedFrom {
        task_id: TaskId::from_u128(3),
        step_id: 2,
        fetched_at_ms: 500,
    });
    assert_eq!(fetched(&won(served), &success()), None);

    let mut unwon = won(fetched_record());
    unwon.winner = None;
    assert_eq!(fetched(&unwon, &success()), None);
}

fn page() -> StoredPage {
    StoredPage {
        from: ServedFrom {
            task_id: TaskId::from_u128(7),
            step_id: 0,
            fetched_at_ms: 1_000,
        },
        holds: holds(vec![DOC.format, PICTURE.format], Some(PAGE)),
        record: fetched_record(),
    }
}

fn site() -> SiteKeys {
    SiteKeys {
        origin: "https://a.example".into(),
        template: None,
    }
}

#[test]
fn a_served_step_is_the_earlier_page_under_the_new_ids_with_no_exit_traffic_or_time() {
    let task = TaskId::from_u128(9);
    let o = served(
        &page(),
        task,
        2,
        &site(),
        &work(vec![DOC.format], vec![TEXT_A.format]),
        5_000,
    );
    assert_eq!((o.task_id, o.step_id, o.claimed_at_ms), (task, 2, 5_000));
    assert_eq!(o.state, RouteState::Cached);
    assert_eq!(o.served_from, Some(page().from));
    assert_eq!((o.proxy_id.as_deref(), o.traffic_bytes), (None, 0));
    assert_eq!(o.timings, Timings::default());
    assert_eq!((o.http_status, o.bytes), (Some(200), 9));
    assert!(o.whole());
    assert_eq!(
        o.artifacts
            .iter()
            .map(|a| a.storage_key.as_str())
            .collect::<Vec<_>>(),
        ["a/1/t/0/doc-a.html"],
        "only the formats the kind makes itself, referenced"
    );
    assert_eq!(o.document, Some(document()));
    assert_eq!(checked_key(&o), Some("a/1/t/0/document.html"));

    let no_parse = served(
        &page(),
        task,
        2,
        &site(),
        &work(vec![PICTURE.format], Vec::new()),
        5_000,
    );
    assert_eq!(no_parse.document, None, "no parse, no document");
    assert_eq!(checked_key(&no_parse), Some("a/1/t/0/picture-a.png"));
}

#[test]
fn a_stored_page_gone_is_a_failed_cached_step() {
    let o = gone(
        &page(),
        TaskId::from_u128(9),
        2,
        &site(),
        5_000,
        Failure::new(FailureReason::NoStoredPage, "gone"),
    );
    assert_eq!(o.state, RouteState::Cached);
    assert_eq!(
        o.failure.as_ref().map(|f| f.reason),
        Some(FailureReason::NoStoredPage)
    );
    assert!(o.artifacts.is_empty() && o.document.is_none());
    assert_eq!(o.served_from, Some(page().from));
}
