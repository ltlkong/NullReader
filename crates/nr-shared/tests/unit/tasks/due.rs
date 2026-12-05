use super::*;

#[test]
fn an_entry_is_one_stable_member() {
    let task = TaskId::from_u128(7);
    let lease = TaskDue::ScrapeLease { task, step: 3 };
    assert_eq!(
        lease.member(),
        r#"{"due":"scrape_lease","task":"00000000-0000-0000-0000-000000000007","step":3}"#
    );
    assert_eq!(
        serde_json::from_str::<TaskDue>(&lease.member()).unwrap(),
        lease
    );
    assert_eq!(lease.task(), task);
    let parse = TaskDue::ParseLease {
        task,
        step: 3,
        parser: "parser-a".into(),
    };
    assert_eq!(
        parse.member(),
        r#"{"due":"parse_lease","task":"00000000-0000-0000-0000-000000000007","step":3,"parser":"parser-a"}"#
    );
    assert_eq!(
        TaskDue::Deadline { task }.member(),
        r#"{"due":"deadline","task":"00000000-0000-0000-0000-000000000007"}"#
    );
    assert_eq!(
        TaskDue::Store { task }.member(),
        r#"{"due":"store","task":"00000000-0000-0000-0000-000000000007"}"#
    );
    assert_eq!(
        TaskDue::Pace { task }.member(),
        r#"{"due":"pace","task":"00000000-0000-0000-0000-000000000007"}"#
    );
    assert_eq!(lease_end(10_000), 12_000);
}

#[test]
fn a_task_without_a_plan_has_its_deadline_and_its_store() {
    let spec = crate::tasks::items::sample::spec(60_000);
    let task = spec.id;
    assert_eq!(
        entries(&spec, None, &[]),
        vec![TaskDue::Deadline { task }, TaskDue::Store { task }]
    );
}

#[test]
fn a_crawl_has_its_pace_besides() {
    let spec = TaskSpec {
        type_spec: crate::model::TaskTypeSpec::Crawl(crate::model::CrawlSpec {
            limit: 10,
            max_depth: 2,
            include: Vec::new(),
            exclude: Vec::new(),
            reach: crate::model::Reach {
                under: None,
                include_subdomains: false,
                sitemap: crate::model::SitemapUse::Include,
            },
            ignore_robots: false,
        }),
        ..crate::tasks::items::sample::spec(60_000)
    };
    let task = spec.id;
    assert_eq!(
        entries(&spec, None, &[]),
        vec![
            TaskDue::Deadline { task },
            TaskDue::Store { task },
            TaskDue::Pace { task }
        ]
    );
}

#[test]
fn a_stored_tasks_sync_names_it_alone() {
    let spec = crate::tasks::items::sample::spec(60_000);
    let sync = SyncDue::of(&spec);
    assert_eq!(
        sync,
        SyncDue {
            task: TaskId::from_u128(7)
        }
    );
    assert_eq!(
        sync.member(),
        r#"{"task":"00000000-0000-0000-0000-000000000007"}"#
    );
    assert_eq!(
        serde_json::from_str::<SyncDue>(&sync.member()).unwrap(),
        sync
    );
}
