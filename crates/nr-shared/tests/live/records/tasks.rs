//! The task rows' SQL against a real Postgres.

use chrono::{DateTime, Utc};
use nr_shared::model::{
    Ended, Failure, FailureReason, MapSpec, Reach, ScraperKind, SitemapUse, TaskEnd, TaskId,
    TaskResult, TaskSpec, TaskTypeSpec, WaitedOn,
};
use sqlx::types::Json;
use sqlx::{AssertSqlSafe, Connection};

use super::super::scratch::{NOTE_WRITES, Scratch, snapshot, spec, succeeded, writes};
use super::{self as tasks, Finish, insert as create};

/// When the tests' tasks finish (unix ms), as the writer's clock reads it.
const FINISHED_MS: u64 = 1_790_000_030_000;

/// [`FINISHED_MS`] as Postgres holds it.
fn finished_at() -> DateTime<Utc> {
    DateTime::from_timestamp_millis(FINISHED_MS as i64).unwrap()
}

/// The planner's creating write.
async fn insert(db: &nr_shared::records::Db, spec: &nr_shared::model::TaskSpec) {
    create(db, spec).await.unwrap();
}

fn failed(id: TaskId) -> TaskResult {
    TaskResult::Failed {
        task_id: id,
        total_ms: 30_000,
        cause: timeout(),
        ended: TaskEnd::Deadline,
    }
}

fn timeout() -> Failure {
    Failure::new(FailureReason::Timeout, "no scraper took the step").waiting_on(WaitedOn::Scraper {
        scraper: ScraperKind::parse("light-a").unwrap(),
    })
}

/// What a test compares of a held result.
fn shape(r: &TaskResult) -> (Ended, Vec<String>, Option<String>, Option<String>, u64) {
    (
        r.status(),
        r.artifacts()
            .iter()
            .map(|a| a.storage_key.clone())
            .collect(),
        r.failure().map(|(e, _)| e.reason.as_str().to_owned()),
        r.scraper().map(|e| e.as_str().to_owned()),
        r.total_ms(),
    )
}

#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn a_finish_is_stored_once_and_a_later_one_answers_what_is_held() {
    let pg = Scratch::new("finish_once").await;
    let id = TaskId::new_v4();
    let spec = spec(id);
    insert(&pg.db, &spec).await;
    let won = succeeded(id);

    let first = tasks::finish(&pg.db, &snapshot(&spec, &won), &won, FINISHED_MS)
        .await
        .unwrap();
    let Finish::Stored(held) = &first else {
        panic!("the first finish stores: {first:?}");
    };
    assert_eq!(shape(held), shape(&won));

    // A replay of the end with another result does not change the row: it answers what the first
    // stored.
    let late = failed(id);
    let second = tasks::finish(&pg.db, &snapshot(&spec, &late), &late, FINISHED_MS)
        .await
        .unwrap();
    let Finish::Before(held) = &second else {
        panic!("a second finish finds the first: {second:?}");
    };
    assert_eq!(shape(held), shape(&won));

    // `finished_at` and `created_at` are the writers' clocks', in UTC, on a session whose zone the
    // schema set to UTC.
    let (zone, finished, text, created): (String, DateTime<Utc>, String, DateTime<Utc>) =
        sqlx::query_as(
            "SELECT current_setting('TimeZone'), finished_at, finished_at::text, created_at
               FROM tasks WHERE id = $1",
        )
        .bind(id)
        .fetch_one(&pg.db)
        .await
        .unwrap();
    assert_eq!(zone, "UTC");
    assert!(text.ends_with("+00"), "{text}");
    assert_eq!(finished, finished_at());
    assert_eq!(
        created,
        DateTime::from_timestamp_millis(spec.created_at_ms as i64).unwrap()
    );
    let status: String = sqlx::query_scalar("SELECT status::text FROM tasks WHERE id = $1")
        .bind(id)
        .fetch_one(&pg.db)
        .await
        .unwrap();
    assert_eq!(status, "success");
    pg.drop_now().await;
}

/// The finishing write keeps the record of every parse that recorded, and leaves out a parse with
/// none.
#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn a_finish_keeps_the_record_of_each_parse() {
    use nr_shared::model::{Format, ParseRecord, ParseSpec};
    use nr_shared::tasks::Parse;

    let pg = Scratch::new("finish_parses").await;
    let id = TaskId::new_v4();
    let spec = spec(id);
    insert(&pg.db, &spec).await;
    let won = succeeded(id);
    let parse = |parser: &str| ParseSpec {
        task_id: id,
        step_id: 1,
        parser: parser.into(),
        content: crate::model::made_up_formats::PAGE,
        url: spec.url.clone(),
        storage_key: format!("d/20260101/{id}/1/doc-a.html"),
        charset: Some("utf-8".into()),
        formats: vec![Format::parse("text-a").unwrap()],
        deadline_at_ms: 30_000,
        snapshots: Vec::new(),
    };
    let record = ParseRecord {
        step_id: 1,
        parser: "parser-a".into(),
        instance: Some("parser-1".into()),
        artifacts: won.artifacts().to_vec(),
        duration_ms: Some(40),
        failure: None,
    };
    let mut task = snapshot(&spec, &won);
    task.parses = vec![
        Parse {
            spec: parse("parser-a"),
            record: Some(record),
        },
        Parse {
            spec: parse("parser-b"),
            record: None,
        },
    ];
    let stored = tasks::finish(&pg.db, &task, &won, FINISHED_MS)
        .await
        .unwrap();
    assert!(matches!(stored, Finish::Stored(_)), "{stored:?}");
    let detail = tasks::find_detail(&pg.db, id).await.unwrap().unwrap();
    let parses: Vec<_> = detail
        .parses
        .iter()
        .map(|r| (r.parser.as_str(), r.instance.as_deref(), r.artifacts.len()))
        .collect();
    assert_eq!(parses, [("parser-a", Some("parser-1"), 1)]);
    pg.drop_now().await;
}

#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn a_finish_without_a_row_finds_none() {
    let pg = Scratch::new("no_row").await;
    let id = TaskId::new_v4();
    let spec = spec(id);
    let won = succeeded(id);
    let finish = tasks::finish(&pg.db, &snapshot(&spec, &won), &won, FINISHED_MS)
        .await
        .unwrap();
    assert!(matches!(finish, Finish::NoRow), "{finish:?}");
    let (finish, request) =
        tasks::finish_lost(&pg.db, id, &timeout(), &TaskEnd::Deadline, FINISHED_MS)
            .await
            .unwrap();
    assert!(matches!(finish, Finish::NoRow), "{finish:?}");
    assert!(request.is_none());
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(&pg.db)
        .await
        .unwrap();
    assert_eq!(rows, 0);
    pg.drop_now().await;
}

#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn the_state_machine_refuses_any_write_to_a_finished_task() {
    let pg = Scratch::new("state_machine").await;
    let id = TaskId::new_v4();
    let spec = spec(id);
    insert(&pg.db, &spec).await;
    let won = succeeded(id);
    tasks::finish(&pg.db, &snapshot(&spec, &won), &won, FINISHED_MS)
        .await
        .unwrap();
    let finished: DateTime<Utc> = sqlx::query_scalar("SELECT finished_at FROM tasks WHERE id = $1")
        .bind(id)
        .fetch_one(&pg.db)
        .await
        .unwrap();

    // A write that does not filter on `todo`, as the worker's does, is
    // refused by the trigger.
    for write in [
        "UPDATE tasks SET status = 'failed' WHERE id = $1",
        "UPDATE tasks SET finished_at = now() - interval '9 days' WHERE id = $1",
    ] {
        let err = sqlx::query(write)
            .bind(id)
            .execute(&pg.db)
            .await
            .unwrap_err();
        let sqlx::Error::Database(err) = err else {
            panic!("{write}: {err}");
        };
        assert_eq!(err.code().as_deref(), Some("23514"), "{write}: {err}");
        assert!(err.message().contains("can no longer be modified"), "{err}");
    }
    let (status, after): (String, DateTime<Utc>) =
        sqlx::query_as("SELECT status::text, finished_at FROM tasks WHERE id = $1")
            .bind(id)
            .fetch_one(&pg.db)
            .await
            .unwrap();
    assert_eq!((status.as_str(), after), ("success", finished));
    pg.drop_now().await;
}

#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn a_lost_task_is_failed_once_and_hands_back_its_request() {
    let pg = Scratch::new("lost").await;
    let id = TaskId::new_v4();
    let spec = spec(id);
    insert(&pg.db, &spec).await;

    let (finish, request) =
        tasks::finish_lost(&pg.db, id, &timeout(), &TaskEnd::Deadline, FINISHED_MS)
            .await
            .unwrap();
    let Finish::Stored(held) = &finish else {
        panic!("the first finish stores: {finish:?}");
    };
    assert_eq!(held.status(), Ended::Failed);
    let (error, why) = held.failure().unwrap();
    assert_eq!(error.reason, FailureReason::Timeout);
    assert_eq!(why, &TaskEnd::Deadline);
    assert_eq!(
        error.waited_on.as_deref(),
        Some(&WaitedOn::Scraper {
            scraper: ScraperKind::parse("light-a").unwrap()
        })
    );
    assert_eq!(request.map(|r| r.id), Some(id));

    // The stored error is the typed failure, as the worker reads it.
    let (reason, waited): (String, serde_json::Value) =
        sqlx::query_as("SELECT error->>'reason', error->'waited_on' FROM tasks WHERE id = $1")
            .bind(id)
            .fetch_one(&pg.db)
            .await
            .unwrap();
    assert_eq!(reason, "timeout");
    assert_eq!(
        waited,
        serde_json::to_value(error.waited_on.as_ref().unwrap()).unwrap()
    );

    let (again, request) =
        tasks::finish_lost(&pg.db, id, &timeout(), &TaskEnd::Deadline, FINISHED_MS)
            .await
            .unwrap();
    assert!(matches!(again, Finish::Before(_)), "{again:?}");
    assert!(
        request.is_none(),
        "only the write that finished it hands back the request"
    );
    let won = succeeded(id);
    let late = tasks::finish(&pg.db, &snapshot(&spec, &won), &won, FINISHED_MS)
        .await
        .unwrap();
    let Finish::Before(held) = &late else {
        panic!("{late:?}");
    };
    assert_eq!(held.status(), Ended::Failed);
    pg.drop_now().await;
}

#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn a_finish_that_waited_on_another_answers_what_the_other_stored() {
    let pg = Scratch::new("race").await;
    for lost in [false, true] {
        let id = TaskId::new_v4();
        let spec = spec(id);
        insert(&pg.db, &spec).await;
        let won = succeeded(id);

        // The other finish holds the row, not committed yet.
        let mut other = pg.conn().await;
        let mut tx = other.begin().await.unwrap();
        sqlx::query(
            "UPDATE tasks SET status = 'success', artifacts = $2, kind = $3, total_ms = $4,
                              finished_at = $5
              WHERE id = $1 AND status = 'todo'",
        )
        .bind(id)
        .bind(Json(won.artifacts()))
        .bind(won.scraper().map(ScraperKind::as_str))
        .bind(won.total_ms() as i64)
        .bind(finished_at())
        .execute(&mut *tx)
        .await
        .unwrap();

        // This one starts (its snapshot taken while the row is `todo`) and
        // waits for the row.
        let db = pg.db.clone();
        let spec2 = spec.clone();
        let this = tokio::spawn(async move {
            if lost {
                tasks::finish_lost(&db, id, &timeout(), &TaskEnd::Deadline, FINISHED_MS)
                    .await
                    .map(|(f, _)| f)
            } else {
                let late = failed(id);
                tasks::finish(&db, &snapshot(&spec2, &late), &late, FINISHED_MS).await
            }
        });
        let mut watch = pg.conn().await;
        loop {
            let waiting: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM pg_stat_activity
                  WHERE datname = current_database() AND wait_event_type = 'Lock'",
            )
            .fetch_one(&mut watch)
            .await
            .unwrap();
            if waiting > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        tx.commit().await.unwrap();

        let finish = this.await.unwrap().unwrap();
        let Finish::Before(held) = &finish else {
            panic!("the waiting finish finds the other's: {finish:?}");
        };
        assert_eq!(shape(held), shape(&won));
        other.close().await.unwrap();
        watch.close().await.unwrap();
    }
    pg.drop_now().await;
}

#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn the_retention_query_finds_finished_tasks_oldest_first_by_its_index() {
    let pg = Scratch::new("retention").await;
    let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().to_utc();
    let ms = |s: &str| u64::try_from(at(s).timestamp_millis()).unwrap();
    // Finished rows are written as they would stand after their finish.
    let rows = [
        ("success", "2026-01-03T00:00:00Z"),
        ("failed", "2026-01-01T00:00:00Z"),
        ("success", "2026-01-02T00:00:00Z"),
        ("success", "2026-01-09T00:00:00Z"),
    ];
    let mut ids = Vec::new();
    for (status, finished) in rows {
        let id = TaskId::new_v4();
        let spec = spec(id);
        sqlx::query(
            "INSERT INTO tasks (id, status, task_type, request, created_at, deadline_at,
                                finished_at, ended)
             VALUES ($1, $2::task_status, 'scrape', $3, $4 - interval '10 seconds',
                     $4 - interval '5 seconds', $4,
                     CASE WHEN $2 = 'failed' THEN '{\"why\": \"deadline\"}'::jsonb END)",
        )
        .bind(id)
        .bind(status)
        .bind(Json(&spec))
        .bind(at(finished))
        .execute(&pg.db)
        .await
        .unwrap();
        ids.push(id);
    }
    // An old task still `todo` is not the retention's.
    let todo = TaskId::new_v4();
    insert(&pg.db, &spec(todo)).await;
    sqlx::query("UPDATE tasks SET created_at = $2 WHERE id = $1")
        .bind(todo)
        .bind(at("2025-12-01T00:00:00Z"))
        .execute(&pg.db)
        .await
        .unwrap();

    assert_eq!(
        tasks::oldest_finished(&pg.db).await.unwrap(),
        Some(ms("2026-01-01T00:00:00Z"))
    );
    let before = ms("2026-01-05T00:00:00Z");
    let expired = tasks::expired(&pg.db, before, 2).await.unwrap();
    assert_eq!(expired, [ids[1], ids[2]]);
    let all = tasks::expired(&pg.db, before, 256).await.unwrap();
    assert_eq!(all, [ids[1], ids[2], ids[0]]);

    // The query is answered from the partial index on `finished_at`.
    let mut conn = pg.conn().await;
    sqlx::raw_sql("SET enable_seqscan = off")
        .execute(&mut conn)
        .await
        .unwrap();
    let plan: Vec<String> =
        sqlx::query_scalar(AssertSqlSafe(format!("EXPLAIN {}", tasks::EXPIRED)))
            .bind(i64::try_from(before).unwrap())
            .bind(256_i64)
            .fetch_all(&mut conn)
            .await
            .unwrap();
    assert!(
        plan.iter().any(|line| line.contains("tasks_finished_idx")),
        "{}",
        plan.join("\n")
    );
    conn.close().await.unwrap();

    // Removal takes finished rows only, even when handed a `todo` one.
    let mut gone = all.clone();
    gone.push(todo);
    assert_eq!(tasks::delete(&pg.db, &gone).await.unwrap(), 3);
    let left: Vec<TaskId> = sqlx::query_scalar("SELECT id FROM tasks ORDER BY created_at")
        .fetch_all(&pg.db)
        .await
        .unwrap();
    assert_eq!(left, [todo, ids[3]]);
    assert_eq!(
        tasks::oldest_finished(&pg.db).await.unwrap(),
        Some(ms("2026-01-09T00:00:00Z"))
    );
    pg.drop_now().await;
}

/// A map's children are inserted in one statement, each with its type, its
/// parent and its deadline to the millisecond; the sweep reads the earliest
/// deadline of a task still `todo` and the tasks it passed; the retention
/// finds the parent alone, its children by it (finished or not), and
/// removes them with it.
#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn a_parents_children_go_with_it_and_the_sweep_reads_their_deadlines() {
    let pg = Scratch::new("children").await;
    let utc = |ms: u64| DateTime::from_timestamp_millis(ms as i64).unwrap();
    let parent = TaskSpec {
        type_spec: TaskTypeSpec::Map(MapSpec {
            limit: 10,
            search: None,
            reach: Reach {
                under: None,
                include_subdomains: false,
                sitemap: SitemapUse::Skip,
            },
        }),
        ..spec(TaskId::new_v4())
    };
    insert(&pg.db, &parent).await;
    let children: Vec<TaskSpec> = (0..3)
        .map(|n| TaskSpec {
            parent: Some(parent.id),
            deadline_at_ms: parent.deadline_at_ms - n * 1_001,
            ..spec(TaskId::new_v4())
        })
        .collect();
    tasks::insert_all(&pg.db, &children).await.unwrap();
    let rows: Vec<(TaskId, String, Option<TaskId>, DateTime<Utc>)> =
        sqlx::query_as("SELECT id, task_type::text, parent_id, deadline_at FROM tasks")
            .fetch_all(&pg.db)
            .await
            .unwrap();
    let row = |id: TaskId| {
        let (_, kind, parent, deadline) = rows.iter().find(|r| r.0 == id).unwrap().clone();
        (kind, parent, deadline)
    };
    assert_eq!(
        row(parent.id),
        ("map".into(), None, utc(parent.deadline_at_ms))
    );
    for c in &children {
        assert_eq!(
            row(c.id),
            ("scrape".into(), Some(parent.id), utc(c.deadline_at_ms))
        );
    }

    // The sweep: the earliest deadline still open, and those at a time or before it, the earliest
    // first.
    assert_eq!(
        tasks::earliest_deadline(&pg.db).await.unwrap(),
        Some(children[2].deadline_at_ms)
    );
    assert_eq!(
        tasks::unfinished(&pg.db, children[1].deadline_at_ms, 10)
            .await
            .unwrap(),
        [children[2].id, children[1].id]
    );

    // The parent and one child finished: the retention finds the parent alone, and its children by
    // it.
    let done = succeeded(parent.id);
    tasks::finish(&pg.db, &snapshot(&parent, &done), &done, FINISHED_MS)
        .await
        .unwrap();
    let lost = failed(children[0].id);
    tasks::finish(&pg.db, &snapshot(&children[0], &lost), &lost, FINISHED_MS)
        .await
        .unwrap();
    let later = FINISHED_MS + 86_400_000;
    let expired = tasks::expired(&pg.db, later, 10).await.unwrap();
    assert_eq!(
        expired,
        [parent.id],
        "a child goes with its parent, never alone"
    );
    let mut found = tasks::children(&pg.db, &[parent.id]).await.unwrap();
    found.sort();
    let mut made: Vec<TaskId> = children.iter().map(|c| c.id).collect();
    made.sort();
    assert_eq!(found, made, "finished or not");

    assert_eq!(tasks::delete(&pg.db, &[parent.id]).await.unwrap(), 1);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM tasks")
        .fetch_one(&pg.db)
        .await
        .unwrap();
    assert_eq!(left, 0, "its children with it");
    pg.drop_now().await;
}

/// A task whose page founded a site template.
#[tokio::test]
#[ignore = "needs Valkey and Postgres: set NR_TEMPLATES_SMOKE_VALKEY and NR_REPO_SMOKE_POSTGRES"]
async fn a_task_whose_page_founded_a_template_writes_postgres_twice() {
    use nr_shared::templates::{self as site_templates, TemplateStore};
    use nr_shared::valkey::ValkeyTemplateStore;

    let url = std::env::var("NR_TEMPLATES_SMOKE_VALKEY").expect("NR_TEMPLATES_SMOKE_VALKEY");
    let kv = nr_shared::valkey::Kv::connect(&url).await.unwrap();
    let pg = Scratch::new("template_founded").await;
    sqlx::raw_sql(NOTE_WRITES).execute(&pg.db).await.unwrap();

    // 1. The planner creates the task.
    let id = TaskId::new_v4();
    let spec = spec(id);
    insert(&pg.db, &spec).await;

    // While it runs: its page is the second of its shape on the origin, and the scraper that files
    // it merges the origin's first template.
    let key = nr_shared::valkey::keys::templates(&spec.origin);
    kv.clear_keys(&[&key]).await;
    let templates = ValkeyTemplateStore::new(kv.clone());
    let now = nr_shared::time::Clock::Wall.now_ms();
    for page in ["p/1", "p/2"] {
        let url = url::Url::parse(&spec.origin).unwrap().join(page).unwrap();
        let shape = url_templates::AddressShape::of(&url);
        let template = url_templates::Template {
            segments: shape.segments.into_iter().map(Some).collect(),
            names: shape.names,
            fingerprint: vec![1, 2, 3],
            pages: 1,
        };
        site_templates::file(&templates, &spec.origin, &template, now)
            .await
            .unwrap();
    }
    let known = templates.read(&spec.origin).await.unwrap();
    assert_eq!(known.version, 2);
    assert_eq!(
        known
            .templates
            .iter()
            .map(|t| t.template.text())
            .collect::<Vec<_>>(),
        ["/p/{a}"]
    );

    // 2. The planner writes the finished task.
    let won = succeeded(id);
    tasks::finish(&pg.db, &snapshot(&spec, &won), &won, FINISHED_MS)
        .await
        .unwrap();

    assert_eq!(
        writes(&pg.db).await,
        [
            ("tasks".to_string(), "INSERT".to_string()),
            ("tasks".to_string(), "UPDATE".to_string()),
        ],
        "created, finished, and nothing in between"
    );
    kv.clear_keys(&[&key]).await;
    pg.drop_now().await;
}

/// Nothing but the tasks is kept here.
#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn no_table_holds_sessions() {
    let pg = Scratch::new("only_tasks").await;
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT tablename::text FROM pg_tables WHERE schemaname = 'public' ORDER BY 1",
    )
    .fetch_all(&pg.db)
    .await
    .unwrap();
    assert_eq!(tables, ["_sqlx_migrations", "tasks"]);
    pg.drop_now().await;
}

#[tokio::test]
#[ignore = "needs Postgres: set NR_REPO_SMOKE_POSTGRES"]
async fn tasks_are_listed_newest_first_a_page_at_a_time_by_the_primary_key() {
    let pg = Scratch::new("newest").await;
    // Ids made one after the other sort by when they were made (UUID v7).
    let map = TaskSpec {
        type_spec: TaskTypeSpec::Map(MapSpec {
            limit: 10,
            search: None,
            reach: Reach {
                under: None,
                include_subdomains: false,
                sitemap: SitemapUse::Skip,
            },
        }),
        ..spec(TaskId::now_v7())
    };
    insert(&pg.db, &map).await;
    let child = TaskSpec {
        parent: Some(map.id),
        ..spec(TaskId::now_v7())
    };
    insert(&pg.db, &child).await;
    let done = spec(TaskId::now_v7());
    insert(&pg.db, &done).await;
    let lost = failed(done.id);
    tasks::finish(&pg.db, &snapshot(&done, &lost), &lost, FINISHED_MS)
        .await
        .unwrap();

    let first = tasks::newest(&pg.db, None, 2).await.unwrap();
    let ids: Vec<TaskId> = first.iter().map(|t| t.spec.id).collect();
    assert_eq!(ids, [done.id, child.id], "newest first, a child among them");
    assert_eq!(first[0].status, Some(Ended::Failed));
    assert_eq!(first[0].ended, Some(TaskEnd::Deadline));
    assert_eq!(first[0].total_ms, Some(30_000));
    assert_eq!(
        first[0].error.as_ref().map(|e| e.reason),
        Some(FailureReason::Timeout)
    );
    assert!(first[0].finished_at_ms.is_some());
    assert_eq!(first[1].status, None);
    assert_eq!(first[1].spec.parent, Some(map.id));
    assert_eq!((first[1].total_ms, first[1].finished_at_ms), (None, None));

    let rest = tasks::newest(&pg.db, Some(child.id), 2).await.unwrap();
    let ids: Vec<TaskId> = rest.iter().map(|t| t.spec.id).collect();
    assert_eq!(ids, [map.id], "the page after the child's");

    // Read by the primary key's index, backwards, whatever the table holds, after an id or from the
    // newest.
    let mut conn = pg.db.acquire().await.unwrap();
    sqlx::query("SET enable_seqscan = off")
        .execute(&mut *conn)
        .await
        .unwrap();
    for after in [Some(child.id), None] {
        let plan: Vec<String> =
            sqlx::query_scalar(AssertSqlSafe(format!("EXPLAIN {}", tasks::NEWEST)))
                .bind(after)
                .bind(2_i64)
                .fetch_all(&mut *conn)
                .await
                .unwrap();
        assert!(
            plan.iter()
                .any(|l| l.contains("Index Scan Backward using tasks_pkey")),
            "{plan:?}"
        );
    }
}
