use nr_shared::model::Country;
use nr_shared::model::{
    CountryChoice, Ended, Failure, FailureReason, MapSpec, Reach, SitemapUse, TaskEnd, TaskSpec,
    TaskStatus, TaskType, TaskTypeSpec,
};

use super::*;

fn spec(id: u128, kind: TaskTypeSpec, parent: Option<TaskId>) -> TaskSpec {
    TaskSpec {
        id: TaskId::from_u128(id),
        type_spec: kind,
        parent,
        url: Some("https://a.example/page".into()),
        original_url: Some("a.example/page?utm_source=x".into()),
        origin: Some("https://a.example".into()),
        formats: Vec::new(),
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions: Vec::new(),
        selectors: std::collections::BTreeMap::default(),
        deadline_at_ms: 1_790_000_030_000,
        traffic_limit_bytes: 1,
        created_at_ms: 1_790_000_000_000 + id as u64,
        reply_to: None,
        max_age_ms: 0,
    }
}

fn open(id: u128) -> Listed {
    Listed {
        spec: spec(id, TaskTypeSpec::Scrape, None),
        status: None,
        error: None,
        ended: None,
        total_ms: None,
        finished_at_ms: None,
    }
}

#[test]
fn a_page_read_one_past_its_size_names_its_last_as_next() {
    let page = page_of(vec![open(3), open(2), open(1)], vec![None; 3], 2);
    let ids: Vec<TaskId> = page.items.iter().map(|t| t.task_id).collect();
    assert_eq!(ids, [TaskId::from_u128(3), TaskId::from_u128(2)]);
    assert_eq!(page.next, Some(TaskId::from_u128(2).to_string()));
}

#[test]
fn the_last_page_has_no_next() {
    let page = page_of(vec![open(2), open(1)], vec![None; 2], 2);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.next, None);
    let empty = page_of(Vec::new(), Vec::new(), 100);
    assert!(empty.items.is_empty());
    assert_eq!(empty.next, None);
}

#[test]
fn a_task_is_shown_by_what_its_row_holds() {
    let todo = summary((open(1), Some(LiveState::Todo)));
    assert_eq!(todo.task_type, TaskType::Scrape);
    assert_eq!(
        todo.url.as_deref(),
        Some("a.example/page?utm_source=x"),
        "as the request sent it"
    );
    assert_eq!(todo.status, TaskStatus::Todo);
    assert_eq!(todo.created_at_ms, 1_790_000_000_001);
    assert_eq!((todo.finished_at_ms, todo.total_ms), (None, None));
    assert!(todo.parent_id.is_none() && todo.error.is_none());
    assert_eq!(
        summary((open(1), Some(LiveState::Running))).status,
        TaskStatus::Running,
        "planned: running"
    );
    assert_eq!(
        summary((open(1), Some(LiveState::Ending))).status,
        TaskStatus::Running,
        "set to end, not yet stored: running"
    );
    assert_eq!(
        summary((open(1), None)).status,
        TaskStatus::Running,
        "a row held todo the task store does not hold: running"
    );

    let parent = TaskId::from_u128(9);
    let failed = summary((
        Listed {
            spec: spec(2, TaskTypeSpec::Scrape, Some(parent)),
            status: Some(Ended::Failed),
            error: Some(Failure::new(FailureReason::Blocked, "403")),
            ended: Some(TaskEnd::Deadline),
            total_ms: Some(1_200),
            finished_at_ms: Some(1_790_000_001_200),
        },
        None,
    ));
    assert_eq!(failed.parent_id, Some(parent));
    assert_eq!(failed.status, TaskStatus::Failed);
    assert_eq!(failed.error.unwrap().reason, FailureReason::Blocked);
    assert_eq!(failed.ended, Some(TaskEnd::Deadline));
    assert_eq!(
        (failed.finished_at_ms, failed.total_ms),
        (Some(1_790_000_001_200), Some(1_200))
    );

    let map = MapSpec {
        reach: Reach {
            under: None,
            include_subdomains: false,
            sitemap: SitemapUse::Include,
        },
        limit: 10,
        search: None,
    };
    let listed = Listed {
        spec: spec(3, TaskTypeSpec::Map(map), None),
        ..open(3)
    };
    assert_eq!(summary((listed, None)).task_type, TaskType::Map);
}
