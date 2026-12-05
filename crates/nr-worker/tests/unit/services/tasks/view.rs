//! A task's detail, from the steps and parses task management records.

use std::sync::Arc;

use nr_shared::model::{
    Artifact, CheckId, CountryChoice, EngineClass, Failure, FailureReason, Format, FormatSpec,
    LiveState, Means, ParseRecord, Plan, ProxyKind, ProxyRef, Route, RouteState, ScraperKind,
    SessionRef, SiteKeys, Step, StepRecord, StoredDocument, TaskResult, TaskSpec, Timings, Verdict,
};
use nr_shared::pool::ItemState;
use nr_shared::producer::{Assignment, Conversion};
use nr_shared::records::{Stored, StoredTask};
use nr_shared::tasks::decide::{self, Won};
use nr_shared::tasks::{Ending, TaskDue, TaskSnapshot, TaskStore, Tasks, lease_end};
use nr_testing::kinds::{heavy_a, light_a};
use nr_testing::tasks::MemoryTaskStore;
use serde_json::{Value, json};
use uuid::Uuid;

use super::detail;
use crate::services::tasks::TaskRecord;

/// Made-up formats: the scrapers' document and what a parser makes of it.
const DOC: FormatSpec = FormatSpec::new("doc-a", "html", "text/html; charset=utf-8", true);
const TEXT_A: FormatSpec = FormatSpec::new("text-a", "txt", "text/plain; charset=utf-8", true);
/// The parser that makes `TEXT_A` of `DOC`.
const PARSER: &str = "parser-a";

const CREATED: u64 = 1_000;
/// Text that must never reach a detail.
const SECRETS: [&str; 8] = [
    "secretpw",
    "isppw",
    "gw.example",
    "isp.example",
    "tok-1",
    "bundle-key",
    "hunter2",
    "user:pass",
];

fn spec(formats: Vec<Format>) -> TaskSpec {
    TaskSpec {
        id: Uuid::from_u128(42),
        type_spec: nr_shared::model::TaskTypeSpec::Scrape,
        parent: None,
        url: "https://user:pass@a.example/p".into(),
        original_url: "https://user:pass@a.example/p".into(),
        origin: "https://a.example".into(),
        formats,
        country: "DE".into(),
        country_chosen: CountryChoice::Named,
        actions: vec![nr_shared::model::Action::Type {
            selector: "#pw".into(),
            text: "hunter2".into(),
            optional: false,
        }],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms: CREATED + 60_000,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: CREATED,
        reply_to: Some("planner-1".into()),
    }
}

/// Every step's share of the task asking for `formats`.
fn work(formats: &[Format]) -> Assignment {
    let conversions = if formats.contains(&TEXT_A.format) {
        vec![Conversion {
            parser: PARSER.into(),
            content: nr_testing::formats::PAGE,
            formats: vec![TEXT_A.format],
        }]
    } else {
        Vec::new()
    };
    Assignment {
        own: vec![DOC.format],
        conversions,
    }
}

fn step(id: u16, kind: ScraperKind, proxy: ProxyRef) -> Step {
    let class = if kind == heavy_a() {
        EngineClass::Heavy
    } else {
        EngineClass::Light
    };
    Step {
        id,
        scraper: kind,
        class,
        late_after_ms: None,
        proxy: Some(proxy),
        route: if id == 0 {
            Route::Session(SessionRef {
                storage_key: "s/bundle-key.json.zst".into(),
                scraper: heavy_a(),
                created_at_ms: 1,
                expires_at_ms: 3_600_000,
                proven: false,
            })
        } else {
            Route::New
        },
        capture_session: false,
        timeout_ms: 20_000,
        offered_at_ms: 0,
        work: Assignment::default(),
    }
}

/// Every route the planner sets.
fn plan() -> Plan {
    let rotating = ProxyRef {
        id: "res-de".into(),
        kind: ProxyKind::Rotating,
        sticky_ms: None,
        url: Some("http://user-session-tok-1:secretpw@gw.example:7000".into()),
        market: Some("DE".into()),
        place: None,
        group: Some("res".into()),
        exit_ip: Some("198.51.100.7".into()),
    };
    let isp = ProxyRef {
        id: "isp-1".into(),
        kind: ProxyKind::Isp,
        sticky_ms: None,
        url: Some("http://ispuser:isppw@isp.example:3128".into()),
        market: None,
        place: None,
        group: None,
        exit_ip: Some("203.0.113.9".into()),
    };
    let local = ProxyRef {
        id: "local".into(),
        kind: ProxyKind::Local,
        sticky_ms: None,
        url: None,
        market: None,
        place: None,
        group: None,
        exit_ip: Some("192.0.2.1".into()),
    };
    Plan {
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: None,
        },
        steps: vec![
            step(0, light_a(), rotating),
            step(1, heavy_a(), isp),
            step(2, heavy_a(), local),
        ],
        heard: Vec::new(),
        late: None,
        planned_at_ms: CREATED + 10,
        notes: vec!["a fact the planner records".into()],
        site_actions: None,
    }
}

/// A step's record as its scraper reports it: claimed at `claimed`, done `total` ms later.
fn step_record(s: &TaskSpec, step: u16, claimed: u64, total: u64) -> StepRecord {
    let kind = if step == 0 { light_a() } else { heavy_a() };
    StepRecord {
        task_id: s.id,
        step_id: step,
        instance: format!("scraper-{kind}-1"),
        scraper: kind,
        claimed_at_ms: claimed,
        url: "https://a.example/p".into(),
        site: plan().site,
        proxy_id: plan()
            .step(step)
            .unwrap()
            .proxy
            .as_ref()
            .map(|p| p.id.clone()),
        sticky_session: step == 0,
        state: if step == 0 {
            RouteState::Session
        } else {
            RouteState::New
        },
        identity: (step == 0).then(|| "builtin/profile-a".into()),
        http_status: Some(200),
        verdict: Some(Verdict::whole()),
        page_opened: false,
        failure: None,
        timings: Timings {
            ttfb_ms: Some(total / 4),
            hold_ms: Some(2),
            render_ms: None,
            fetch_ms: Some(total / 2),
            store_ms: None,
            total_ms: total,
            ..Timings::default()
        },
        bytes: 1_234,
        traffic_bytes: 0,
        artifacts: Vec::new(),
        document: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
    }
}

fn artifact(s: &TaskSpec, step: u16, format: FormatSpec) -> Artifact {
    Artifact {
        storage_key: nr_shared::storage_key::artifact(s.id, step, &format),
        format: format.format,
        size: 10,
        content_type: format.content_type.into(),
    }
}

struct World {
    store: Arc<MemoryTaskStore>,
    tasks: Tasks,
    spec: TaskSpec,
}

/// A task asking for `formats`, its first routes (the light and the heavy step) set by the planner.
async fn world(formats: Vec<Format>) -> World {
    let store = Arc::new(MemoryTaskStore::default());
    let tasks = Tasks::new(
        store.clone(),
        nr_shared::time::Clock::simulated(1_700_000_000_000),
    );
    let spec = spec(formats);
    store.create_now(spec.clone());
    let w = World { store, tasks, spec };
    let mut first = w.routes();
    first.steps.truncate(2);
    let read = w.snapshot();
    w.tasks
        .planned(&w.spec, &first, 0, read.counters(), CREATED + 20)
        .await
        .unwrap();
    w
}

impl World {
    fn snapshot(&self) -> TaskSnapshot {
        self.store
            .inspect(|s| s.tasks[&self.spec.id].snapshot())
            .unwrap()
    }

    /// Every route of the plan, each with its share of the task.
    fn routes(&self) -> Plan {
        let mut plan = plan();
        for step in &mut plan.steps {
            step.work = work(&self.spec.formats);
        }
        plan
    }

    /// The planner hears the ended steps and adds the last route at `now_ms`, as it read the task.
    async fn add_last_route(&self, now_ms: u64) {
        let read = self.snapshot();
        let mut plan = read.plan.clone().unwrap();
        plan.heard = read.given_up.iter().map(|g| g.step_id).collect();
        plan.heard.extend(read.attempts.iter().map(|a| a.step_id));
        let from = plan.steps.len();
        plan.steps.push(self.routes().steps[2].clone());
        self.tasks
            .planned(&self.spec, &plan, from, read.counters(), now_ms)
            .await
            .unwrap();
    }

    /// Step `step` delivering its whole share.
    fn delivered(&self, step: u16, claimed: u64, total: u64) -> StepRecord {
        let mut o = step_record(&self.spec, step, claimed, total);
        let page = artifact(&self.spec, step, DOC);
        if !work(&self.spec.formats).conversions.is_empty() {
            o.document = Some(StoredDocument {
                content: nr_testing::formats::PAGE,
                storage_key: page.storage_key.clone(),
                size: page.size,
                charset: Some("utf-8".into()),
                snapshots: Vec::new(),
            });
        }
        o.artifacts = vec![page];
        o
    }

    async fn report(&self, o: &StepRecord) {
        let at = o.claimed_at_ms + o.timings.total_ms;
        let start = self.store.step_start(o.task_id, o.step_id).await.unwrap();
        self.tasks.step_finished(&start, o, at).await.unwrap();
    }

    /// The parser reports its parse of the winning step's document.
    async fn parsed(&self, record: &ParseRecord, now_ms: u64) {
        let read = self.snapshot();
        let parse = read
            .parses
            .iter()
            .find(|p| p.spec.parser == record.parser)
            .expect("the win set the parse");
        self.tasks
            .parse_finished(&parse.spec, record, now_ms)
            .await
            .unwrap();
    }

    /// The planner ends the task with what its win came to.
    async fn end_won(&self, now_ms: u64) {
        let read = self.snapshot();
        let Some(Won::Done(result)) = decide::won(&read, now_ms) else {
            panic!("the task is not done: {read:?}");
        };
        self.end(&read, &result, now_ms).await;
    }

    async fn end(&self, read: &TaskSnapshot, result: &TaskResult, now_ms: u64) {
        let ending = self.tasks.end(read, None, result, now_ms).await.unwrap();
        assert!(
            matches!(ending, Ending::Ended { now: true, .. }),
            "{ending:?}"
        );
    }

    /// The detail as the live data gives it.
    fn live(&self, in_pool: Vec<(u16, Result<ItemState, String>)>) -> Value {
        let record = TaskRecord::live(self.snapshot(), in_pool).unwrap();
        serde_json::to_value(detail(record)).unwrap()
    }

    /// The detail once the planner wrote the finished task.
    fn stored(&self, finished_at_ms: u64) -> Value {
        let snapshot = self.snapshot();
        let row = StoredTask {
            spec: snapshot.spec,
            state: Stored::Finished(Box::new(snapshot.result.unwrap())),
            plan: snapshot.plan.as_ref().map(Plan::without_proxy_urls),
            attempts: snapshot.attempts,
            given_up: snapshot.given_up,
            parses: snapshot
                .parses
                .into_iter()
                .filter_map(|p| p.record)
                .collect(),
            finished_at_ms: Some(finished_at_ms),
        };
        let json = serde_json::to_string(&detail(TaskRecord::stored(row))).unwrap();
        serde_json::from_str(&json).unwrap()
    }
}

fn assert_no_secret(detail: &Value) {
    let text = detail.to_string();
    for secret in SECRETS {
        assert!(!text.contains(secret), "{secret} in {text}");
    }
}

/// The detail without what tells the two readings apart.
fn shape(mut v: Value) -> Value {
    let map = v.as_object_mut().unwrap();
    for key in ["source", "finished_at_ms"] {
        map.remove(key);
    }
    v
}

/// The live detail of a task its planner ended, beside the stored one.
fn ended_alike(live: &Value, stored: &Value) {
    assert_eq!(live["status"], "running", "not finished before Postgres");
    assert_eq!(live["artifacts"], json!([]), "no result shown live");
    for key in ["error", "ended", "total_ms", "not_made", "pages"] {
        assert!(live.get(key).is_none(), "{key} shown live: {live}");
    }
    let without_result = |v: &Value| {
        let mut v = shape(v.clone());
        let map = v.as_object_mut().unwrap();
        for key in [
            "status",
            "artifacts",
            "error",
            "ended",
            "total_ms",
            "not_made",
            "pages",
        ] {
            map.remove(key);
        }
        v
    };
    assert_eq!(without_result(live), without_result(stored), "same shape");
}

#[tokio::test]
async fn failed_routes_then_another_live_and_stored_alike() {
    let w = world(vec![TEXT_A.format, DOC.format]).await;

    // The first routes: the light step is refused at a challenge, the heavy one runs out of time.
    let mut refused = step_record(&w.spec, 0, CREATED + 70, 300);
    refused.http_status = Some(403);
    refused.verdict = Some(Verdict {
        means: Some(Means::Challenged),
        rule: Some("vendor-a-challenge".into()),
        vendor: Some("vendor-a".into()),
        check: Some(CheckId::from_static("one-button")),
    });
    refused.failure = Some(Failure::new(
        FailureReason::Blocked,
        "challenged at http://user-session-tok-1:secretpw@[proxy]",
    ));
    w.report(&refused).await;
    let mut timed_out = step_record(&w.spec, 1, CREATED + 90, 20_000);
    timed_out.timings = Timings {
        ttfb_ms: None,
        hold_ms: None,
        fetch_ms: None,
        total_ms: 20_000,
        ..timed_out.timings
    };
    timed_out.verdict = None;
    timed_out.http_status = None;
    timed_out.failure = Some(Failure::new(
        FailureReason::Timeout,
        "step deadline reached while fetching",
    ));
    w.report(&timed_out).await;
    // Handed back, the planner sets one more route.
    w.add_last_route(CREATED + 90 + 20_000).await;

    // Mid-flight: the last route waiting in its pool.
    let unread = w.live(vec![(
        2,
        Err("the pool steps was not read: refused".into()),
    )]);
    assert_eq!(
        unread["in_progress"],
        json!([{"step_id": 2, "kind": "heavy-a", "state": "unknown",
            "error": "the pool steps was not read: refused"}])
    );
    let live = w.live(vec![(2, Ok(ItemState::Open))]);
    assert_eq!(live["source"], "live");
    assert_eq!(live["status"], "running");
    let offered: Vec<u64> = live["plan"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["offered_at_ms"].as_u64().unwrap())
        .collect();
    assert_eq!(
        offered,
        vec![CREATED + 20, CREATED + 20, CREATED + 90 + 20_000],
        "the routes in the order set, each with when it was offered"
    );
    assert_eq!(
        live["in_progress"],
        json!([{"step_id": 2, "kind": "heavy-a", "state": "waiting"}])
    );
    let first = &live["steps"][0];
    assert_eq!(first["outcome"], "failed");
    assert_eq!(first["instance"], "scraper-light-a-1");
    assert_eq!(first["timings"]["pool_wait_ms"], 50);
    assert_eq!(first["finished_at_ms"], CREATED + 70 + 300);
    assert_eq!(first["identity"], "builtin/profile-a");
    assert_eq!(
        first["verdict"],
        json!({"page": "challenged", "rule": "vendor-a-challenge", "vendor": "vendor-a", "check": "one-button"})
    );
    assert_eq!(
        first["proxy"],
        json!({"seed": "res-de", "kind": "rotating", "group": "res", "market": "DE",
            "exit_ip": "198.51.100.7", "sticky_session": true})
    );
    assert_eq!(first["route"], "session");
    assert_eq!(first["parsers"], json!([]));
    let second = &live["steps"][1];
    assert_eq!(second["outcome"], "failed");
    assert_eq!(second["failure"]["reason"], "timeout");
    assert_eq!(
        second["timings"],
        json!({"pool_wait_ms": 70, "total_ms": 20_000})
    );
    assert!(second.get("verdict").is_none(), "stopped before a page");
    assert_eq!(live["request"]["url"], "https://***@a.example/p");
    assert!(
        live["request"].get("timeout_ms").is_none(),
        "a request names no time"
    );
    assert_eq!(live["request"]["sync"], true);
    assert_no_secret(&live);

    // The last route wins: the scraper stores the page, once, for itself and for the parse its win
    // sets.
    let mut won = w.delivered(2, CREATED + 20_200, 900);
    won.timings.store_ms = Some(40);
    w.report(&won).await;
    // The parse is out: nothing of it is shown until its record.
    let parsing = w.live(Vec::new());
    assert_eq!(parsing["status"], "running");
    assert_eq!(parsing["steps"][2]["outcome"], "succeeded");
    assert_eq!(parsing["steps"][2]["parsers"], json!([]));

    // The parser makes the text; the planner ends the task.
    let record = ParseRecord {
        step_id: 2,
        parser: PARSER.into(),
        instance: Some("parser-a-1".into()),
        artifacts: vec![artifact(&w.spec, 2, TEXT_A)],
        duration_ms: Some(120),
        failure: None,
    };
    w.parsed(&record, CREATED + 21_150).await;
    w.end_won(CREATED + 21_200).await;

    let live = w.live(Vec::new());
    let stored = w.stored(CREATED + 21_300);
    assert_eq!(stored["status"], "success");
    assert_eq!(stored["source"], "stored");
    assert_eq!(stored["finished_at_ms"], CREATED + 21_300);
    assert_eq!(stored["total_ms"], 21_200);
    ended_alike(&live, &stored);
    assert_no_secret(&live);
    assert_no_secret(&stored);

    let producers: Vec<(String, String, String)> = stored["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            let p = &a["producer"];
            (
                a["format"].as_str().unwrap().into(),
                p["kind"].as_str().unwrap().into(),
                p["instance"].as_str().unwrap().into(),
            )
        })
        .collect();
    assert_eq!(
        producers,
        vec![
            ("text-a".into(), "parser".into(), "parser-a-1".into()),
            ("doc-a".into(), "scraper".into(), "scraper-heavy-a-1".into()),
        ],
        "in the order the formats were asked for"
    );
    let winner = &stored["steps"][2];
    assert_eq!(winner["step_id"], 2);
    assert_eq!(winner["timings"]["pool_wait_ms"], 110);
    assert_eq!(
        winner["parsers"],
        json!([{"parser": "parser-a", "instance": "parser-a-1", "formats": ["text-a"],
            "duration_ms": 120}])
    );
    assert_eq!(winner["timings"]["store_ms"], 40);
    assert_eq!(
        winner["proxy"]["seed"], "local",
        "the local seed is shown like any other"
    );
    assert_eq!(stored["plan"]["planned_at_ms"], CREATED + 10);
    assert_eq!(
        stored["plan"]["notes"],
        json!(["a fact the planner records"]),
        "the planner's notes are kept with the plan"
    );
    assert_eq!(stored["plan"]["steps"][0]["route"], "session");
    assert_eq!(stored["plan"]["steps"][1]["route"], "new");
    // The class is the step's, as the planner set it.
    assert_eq!(stored["plan"]["steps"][0]["class"], "light");
    assert_eq!(stored["plan"]["steps"][2]["class"], "heavy");
}

#[tokio::test]
async fn a_race_won_without_a_parser_and_its_canceled_loser() {
    let w = world(vec![DOC.format]).await;
    let mut won = w.delivered(1, CREATED + 30, 1_500);
    won.timings.store_ms = Some(15);
    assert!(won.document.is_none(), "no parse reads it");
    w.report(&won).await;
    // The loser stops on the cancel and says what it knew by then.
    let mut loser = step_record(&w.spec, 0, CREATED + 25, 1_510);
    loser.timings = Timings {
        fetch_ms: None,
        ..loser.timings
    };
    loser.failure = Some(Failure::new(FailureReason::Canceled, "step canceled"));
    w.report(&loser).await;
    w.end_won(CREATED + 1_540).await;

    let stored = w.stored(CREATED + 1_600);
    assert_eq!(stored["status"], "success");
    let outcomes: Vec<&str> = stored["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes, vec!["canceled", "succeeded"]);
    assert_eq!(stored["steps"][0]["timings"]["ttfb_ms"], 377);
    assert!(stored["steps"][0]["timings"].get("fetch_ms").is_none());
    assert_eq!(stored["steps"][1]["parsers"], json!([]));
    assert_eq!(
        stored["artifacts"][0]["producer"],
        json!({"kind": "scraper", "name": "heavy-a", "instance": "scraper-heavy-a-1", "step_id": 1})
    );
    assert_eq!(
        stored["plan"]["steps"].as_array().unwrap().len(),
        2,
        "only the routes the planner set"
    );
    assert_eq!(stored["in_progress"], json!([]));
    ended_alike(&w.live(Vec::new()), &stored);
    assert_no_secret(&stored);
}

/// A parse no parser took by its lease's end is given up.
#[tokio::test]
async fn a_parse_given_up_is_shown_on_its_step_with_why() {
    let w = world(vec![TEXT_A.format, DOC.format]).await;
    w.report(&w.delivered(1, CREATED + 30, 1_500)).await;
    let at = lease_end(w.spec.deadline_at_ms);
    let lease = TaskDue::ParseLease {
        task: w.spec.id,
        step: 1,
        parser: PARSER.into(),
    };
    w.tasks.run_due(&lease, at).await.unwrap();
    w.end_won(at).await;

    let live = w.live(Vec::new());
    let stored = w.stored(at + 100);
    assert_eq!(stored["status"], "failed");
    let parse = &stored["steps"][0]["parsers"][0];
    assert_eq!(parse["parser"], PARSER);
    assert_eq!(parse["formats"], json!([]));
    assert!(parse.get("instance").is_none(), "{parse}");
    assert!(parse.get("duration_ms").is_none(), "{parse}");
    assert_eq!(parse["failure"]["reason"], "not_taken");
    assert_eq!(parse["failure"]["waited_on"]["parser"], PARSER);
    let error = stored["error"]["message"].as_str().unwrap();
    assert!(error.starts_with("parser parser-a: "), "{error}");
    assert_eq!(stored["artifacts"], json!([]));
    ended_alike(&live, &stored);
}

/// Steps no scraper took before their leases ended are given up.
#[tokio::test]
async fn steps_given_up_are_listed_with_why() {
    let w = world(vec![DOC.format]).await;
    let leases = lease_end(CREATED + 20 + 20_000);
    for step in [0, 1] {
        let lease = TaskDue::ScrapeLease {
            task: w.spec.id,
            step,
        };
        w.tasks.run_due(&lease, leases).await.unwrap();
    }
    let deadline = TaskDue::Deadline { task: w.spec.id };
    w.tasks
        .run_due(&deadline, w.spec.deadline_at_ms)
        .await
        .unwrap();
    let read = w.snapshot();
    assert!(read.deadline_passed);
    let result = w.tasks.deadline_failure(&read, w.spec.deadline_at_ms).await;
    w.end(&read, &result, w.spec.deadline_at_ms).await;

    let live = w.live(Vec::new());
    let stored = w.stored(CREATED + 61_000);
    assert_eq!(stored["status"], "failed");
    assert_eq!(live["steps"], json!([]));
    let given_up = live["given_up"].as_array().unwrap();
    let listed: Vec<(u64, &str, &str)> = given_up
        .iter()
        .map(|g| {
            (
                g["step_id"].as_u64().unwrap(),
                g["kind"].as_str().unwrap(),
                g["failure"]["reason"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        vec![(0, "light-a", "not_taken"), (1, "heavy-a", "not_taken")]
    );
    ended_alike(&live, &stored);
}

/// A task's live data before anything happened to it.
fn todo(s: TaskSpec) -> TaskSnapshot {
    TaskSnapshot {
        leader: None,
        replied: None,
        followers: Vec::new(),
        spec: s,
        status: Some(LiveState::Todo),
        plan: None,
        planned: 0,
        ends: 0,
        result: None,
        attempts: Vec::new(),
        given_up: Vec::new(),
        late: None,
        winner: None,
        parses: Vec::new(),
        deadline_passed: false,
        traffic_bytes: 0,
        child_ends: Vec::new(),
        parent_state: None,
    }
}

#[test]
fn a_task_not_planned_yet_has_only_its_request() {
    let v = serde_json::to_value(detail(
        TaskRecord::live(todo(spec(vec![TEXT_A.format])), Vec::new()).unwrap(),
    ))
    .unwrap();
    assert_eq!(v["status"], "todo");
    assert!(v.get("plan").is_none() && v.get("total_ms").is_none());
    assert_eq!(v["steps"], json!([]));
    assert_eq!(
        v["request"]["actions"],
        json!(["type into \"#pw\" (7 chars)"])
    );
    assert_eq!(v["request"]["kind"], json!({"type": "scrape"}));
    assert!(v["request"].get("parent").is_none(), "no parent: {v}");
    assert!(v.get("pages").is_none(), "no pages: {v}");
    assert_no_secret(&v);
}

/// A crawl's page shows its parent.
#[test]
fn a_child_shows_its_parent() {
    let mut s = spec(vec![TEXT_A.format]);
    s.parent = Some(Uuid::from_u128(7));
    let v = serde_json::to_value(detail(TaskRecord::live(todo(s), Vec::new()).unwrap())).unwrap();
    assert_eq!(v["request"]["parent"], json!(Uuid::from_u128(7)));
}

/// The request's selectors are shown as given; with none, not at all.
#[test]
fn the_request_shows_its_selectors_as_given() {
    let view = |s: TaskSpec| -> Value {
        serde_json::to_value(detail(TaskRecord::live(todo(s), Vec::new()).unwrap())).unwrap()
    };
    let none = view(spec(vec![TEXT_A.format]));
    assert!(none["request"].get("selectors").is_none(), "{none}");

    let given = json!({
        "price": { "css": ".price", "attribute": "data-amount" },
        "hrefs": { "xpath": "//a/@href", "all": true },
    });
    let mut s = spec(vec![TEXT_A.format]);
    s.selectors = serde_json::from_value(given.clone()).unwrap();
    let shown = view(s);
    assert_eq!(shown["request"]["selectors"], given);
}
