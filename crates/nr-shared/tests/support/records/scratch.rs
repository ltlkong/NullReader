//! A scratch Postgres database with the tasks' schema, and the tasks the live tests write to it.

#![allow(
    unreachable_pub,
    reason = "compiled here and as a public module of nr-testing, which other crates' tests use"
)]

use nr_shared::model::{
    Artifact, Country, CountryChoice, Format, LiveState, ScraperKind, TaskId, TaskResult, TaskSpec,
};
use nr_shared::records::{Db, migrator};
use nr_shared::tasks::TaskSnapshot;
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPoolOptions};
use sqlx::{AssertSqlSafe, Connection};

/// A scratch database, dropped by [`Scratch::drop_now`].
pub struct Scratch {
    admin: PgConnectOptions,
    name: String,
    /// A pool of connections to the scratch database.
    pub db: Db,
}

/// The server's options left out: they hold its password.
impl std::fmt::Debug for Scratch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scratch")
            .field("name", &self.name)
            .field("db", &self.db)
            .finish_non_exhaustive()
    }
}

impl Scratch {
    /// `nr_smoke_<test>` made afresh on the server `NR_REPO_SMOKE_POSTGRES` names, with the
    /// migrations applied.
    pub async fn new(test: &str) -> Self {
        let url = std::env::var("NR_REPO_SMOKE_POSTGRES").expect("NR_REPO_SMOKE_POSTGRES");
        let admin: PgConnectOptions = url.parse().unwrap();
        let name = format!("nr_smoke_{test}");
        let mut conn = PgConnection::connect_with(&admin).await.unwrap();
        drop_database(&mut conn, &name).await;
        sqlx::raw_sql(AssertSqlSafe(format!("CREATE DATABASE {name}")))
            .execute(&mut conn)
            .await
            .unwrap();
        conn.close().await.unwrap();
        let db = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(admin.clone().database(&name))
            .await
            .unwrap();
        migrator().run(&db).await.unwrap();
        // The migration set the database's zone.
        db.close().await;
        let db = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(admin.clone().database(&name))
            .await
            .unwrap();
        Self { admin, name, db }
    }

    /// A connection of its own to the scratch database.
    pub async fn conn(&self) -> PgConnection {
        PgConnection::connect_with(&self.admin.clone().database(&self.name))
            .await
            .unwrap()
    }

    /// Close the pool and drop the scratch database.
    pub async fn drop_now(self) {
        self.db.close().await;
        let mut conn = PgConnection::connect_with(&self.admin).await.unwrap();
        drop_database(&mut conn, &self.name).await;
        conn.close().await.unwrap();
    }
}

async fn drop_database(conn: &mut PgConnection, name: &str) {
    sqlx::raw_sql(AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS {name} WITH (FORCE)"
    )))
    .execute(conn)
    .await
    .unwrap();
}

/// A task `id` for a page of the bench origin, in one made-up format.
pub fn spec(id: TaskId) -> TaskSpec {
    TaskSpec {
        id,
        type_spec: nr_shared::model::TaskTypeSpec::Scrape,
        parent: None,
        url: Some("http://nr-bench-origin/page.html".into()),
        original_url: Some("http://nr-bench-origin/page.html".into()),
        origin: Some("http://nr-bench-origin".into()),
        formats: vec![Format::parse("text-a").unwrap()],
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: 1_790_000_030_000,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: 1_790_000_000_000,
        reply_to: None,
        max_age_ms: 0,
    }
}

/// A successful result of task `id`, with one stored artifact.
pub fn succeeded(id: TaskId) -> TaskResult {
    TaskResult::Success {
        task_id: id,
        artifacts: vec![Artifact {
            format: Format::parse("text-a").unwrap(),
            storage_key: format!("a/20260101/{id}/text-a.txt"),
            size: 42,
            content_type: "text/plain".into(),
        }],
        scraper: Some(ScraperKind::parse("light-a").unwrap()),
        total_ms: 120,
        pages: Vec::new(),
        not_made: Vec::new(),
        results: Vec::new(),
        served_from: None,
    }
}

/// The live data of a task of `spec` set to end with `result`: no plan, no step, no parse.
pub fn snapshot(spec: &TaskSpec, result: &TaskResult) -> TaskSnapshot {
    TaskSnapshot {
        spec: spec.clone(),
        status: Some(LiveState::Ending),
        plan: None,
        planned: 0,
        ends: 0,
        result: Some(result.clone()),
        attempts: vec![],
        given_up: vec![],
        late: None,
        winner: None,
        parses: vec![],
        deadline_passed: false,
        traffic_bytes: 0,
        child_ends: Vec::new(),
        parent_state: None,
    }
}

/// A statement-level note of every write to every table of the schema.
pub const NOTE_WRITES: &str = r"
CREATE TABLE smoke_writes (n bigserial PRIMARY KEY, tbl text NOT NULL, op text NOT NULL);
CREATE FUNCTION smoke_note() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    INSERT INTO smoke_writes (tbl, op) VALUES (TG_TABLE_NAME, TG_OP);
    RETURN NULL;
END $$;
DO $$
DECLARE t text;
BEGIN
    FOR t IN SELECT tablename FROM pg_tables
              WHERE schemaname = 'public' AND tablename NOT IN ('smoke_writes', '_sqlx_migrations')
    LOOP
        EXECUTE format(
            'CREATE TRIGGER smoke_note AFTER INSERT OR UPDATE OR DELETE ON %I
             FOR EACH STATEMENT EXECUTE FUNCTION smoke_note()', t);
    END LOOP;
END $$;
";

/// The writes [`NOTE_WRITES`] noted, in order: (table, operation).
pub async fn writes(db: &Db) -> Vec<(String, String)> {
    sqlx::query_as("SELECT tbl, op FROM smoke_writes ORDER BY n")
        .fetch_all(db)
        .await
        .unwrap()
}
