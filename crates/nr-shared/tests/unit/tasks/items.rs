use crate::model::Country;
use uuid::Uuid;

use super::sample::{first_routes, plan, spec};
use super::*;
use crate::model::made_up_kinds::{heavy_a, light_a};

/// `plan` with every step set in its pool at `at_ms`.
fn offered(mut plan: Plan, at_ms: u64) -> Plan {
    for step in &mut plan.steps {
        step.offered_at_ms = at_ms;
    }
    plan
}

fn job(p: &Plan, step: StepId) -> ScrapeJob {
    claimed_job(&spec(30_000), p, step, &HashMap::new()).unwrap()
}

#[test]
fn one_item_per_added_step_in_its_kinds_pool_holding_only_its_id() {
    let mut p = offered(plan(), 1_000);
    p.steps[2].route = crate::model::Route::Warm {
        instance: "scraper-heavy-a-1".into(),
    };
    let items = step_offers(&spec(30_000), &p, 0);
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].pool, pool::steps(&light_a()));
    assert_eq!(items[1].pool, pool::steps(&heavy_a()));
    let id = Uuid::from_u128(7);
    assert_eq!(
        items[1].item,
        PoolItem {
            id: format!("{id}:1"),
            tag: None,
        },
        "a step on no warm route is any instance's: untagged"
    );
    assert_eq!(
        items[2].item,
        PoolItem {
            id: format!("{id}:2"),
            tag: Some("scraper-heavy-a-1".into()),
        },
        "a warm route's step is tagged with the instance that holds its warm state"
    );
    let leases: Vec<u64> = items.iter().map(|i| i.lease_end_ms).collect();
    assert_eq!(
        leases,
        [6_000, 21_000, 30_000].map(|deadline| deadline + due::REPORT_MARGIN_MS),
        "each step's lease ends a report margin past its own deadline, never past the task's"
    );
    let added = step_offers(&spec(30_000), &p, 2);
    assert_eq!(
        added.iter().map(|i| i.step).collect::<Vec<_>>(),
        vec![2],
        "only the steps from `from` on"
    );
    assert!(step_offers(&spec(30_000), &p, 7).is_empty());
}

#[test]
fn the_claim_builds_the_job_from_the_task() {
    let p = offered(plan(), 1_000);
    let (light, heavy) = (job(&p, 0), job(&p, 1));
    assert_eq!((light.step_id, light.deadline_at_ms), (0, 6_000));
    assert_eq!((heavy.step_id, heavy.deadline_at_ms), (1, 21_000));
    assert_eq!(heavy.url, "https://a.example/p");
    assert_eq!(heavy.site.template.as_deref(), Some("tpl_1"));
    assert_eq!(
        (heavy.delivers, heavy.loads),
        (crate::model::Delivers::Page, crate::model::Loads::Whole)
    );
    assert_eq!(
        job(&p, 2).deadline_at_ms,
        30_000,
        "never past the task deadline"
    );
    assert_eq!(
        claimed_job(
            &spec(30_000),
            &offered(first_routes(), 1_000),
            2,
            &HashMap::new()
        )
        .unwrap_err(),
        "its plan has no step 2",
        "a step the plan does not hold yet"
    );
    // The traffic the task's steps used is the job's to spend no more of.
    let used = HashMap::from([(fields::TRAFFIC.to_string(), "1000".to_string())]);
    let job = claimed_job(&spec(30_000), &p, 0, &used).unwrap();
    assert_eq!(
        job.traffic_left_bytes,
        super::super::TRAFFIC_LIMIT_BYTES - 1_000
    );
    // The request's own actions are every step's.
    let own = TaskSpec {
        actions: vec![crate::model::Action::Scroll { screens: Some(2) }],
        ..spec(30_000)
    };
    let job = claimed_job(&own, &p, 1, &HashMap::new()).unwrap();
    assert_eq!(job.actions, own.actions);
    assert_eq!(job.site_actions, None);
    // The task's country is every step's, whatever country its exit is in.
    let mut abroad = p.clone();
    abroad.steps[1].proxy = Some(
        serde_json::from_value(serde_json::json!({
            "id": "isp1", "kind": "isp", "url": "http://p:1",
            "place": {"country": "CA", "timezone": "America/Toronto"}
        }))
        .unwrap(),
    );
    let job = claimed_job(&spec(30_000), &abroad, 1, &HashMap::new()).unwrap();
    assert_eq!(
        job.proxy.as_ref().and_then(crate::model::ProxyRef::country),
        Some(Country::from_static("CA"))
    );
    assert_eq!(job.country, Some(Country::from_static("US")));
    // So are the site actions its plan gives, saying which they are.
    let given = Plan {
        site_actions: Some(crate::model::SiteActions {
            id: "watch".into(),
            steps: vec![crate::model::Action::Scroll { screens: Some(3) }],
        }),
        ..p.clone()
    };
    let job = claimed_job(&spec(30_000), &given, 1, &HashMap::new()).unwrap();
    assert_eq!(
        job.actions,
        [crate::model::Action::Scroll { screens: Some(3) }]
    );
    assert_eq!(job.site_actions.as_deref(), Some("watch"));
}

/// A task gone is told apart from one that does not read, which says why.
#[test]
fn a_claimed_step_of_a_task_gone_is_gone_and_one_that_does_not_read_says_why() {
    let p = offered(plan(), 1_000);
    let id = format!("{}:0", spec(30_000).id);
    let live = |plan: &str, traffic: &str| {
        HashMap::from([
            (
                fields::SPEC.to_string(),
                serde_json::to_string(&spec(30_000)).unwrap(),
            ),
            (fields::PLAN.to_string(), plan.to_string()),
            (fields::TRAFFIC.to_string(), traffic.to_string()),
        ])
    };
    let plan_json = serde_json::to_string(&p).unwrap();
    assert!(matches!(
        picked_step(&id, live(&plan_json, "0"), false),
        Work::Read(_)
    ));
    assert!(
        matches!(picked_step(&id, HashMap::new(), false), Work::Gone),
        "gone"
    );
    let unread = |work: Work<PickedStep>| match work {
        Work::Unread(why) => why,
        _ => panic!("read"),
    };
    assert!(unread(picked_step(&id, live("{", "0"), false)).starts_with("plan: "));
    assert!(unread(picked_step(&id, live(&plan_json, "lots"), false)).starts_with("traffic: "));
    let not_in_plan = format!("{}:9", spec(30_000).id);
    assert_eq!(
        unread(picked_step(&not_in_plan, live(&plan_json, "0"), false)),
        "its plan has no step 9"
    );
}

#[test]
fn a_step_captures_a_session_as_its_plan_says() {
    let mut p = offered(plan(), 1_000);
    // Carrying the session: its route reaches the job, and nothing is captured.
    let alive = job(&p, 2);
    assert!(alive.route.session().is_some() && !alive.capture_session);
    // The claim copies what the planner decided, whatever the step's kind or route.
    p.steps[1].capture_session = true;
    p.steps[0].capture_session = false;
    assert!(job(&p, 1).capture_session);
    assert!(!job(&p, 0).capture_session);
}

fn won_step(step_id: StepId) -> StepRecord {
    serde_json::from_value(serde_json::json!({
        "task_id": spec(30_000).id, "step_id": step_id, "kind": "heavy-a",
        "url": "https://a.example/p?after=redirect",
        "site": {"origin": "https://a.example", "template": null},
        "proxy_id": null, "state": "new", "http_status": 200, "failure": null,
        "timings": {"ttfb_ms": null, "fetch_ms": null, "total_ms": 1}, "bytes": 1,
        "session_captured": null,
    }))
    .unwrap()
}

fn parse(parser: &str, formats: Vec<crate::model::Format>) -> ParseSpec {
    ParseSpec {
        sheets: Vec::new(),
        task_id: spec(30_000).id,
        step_id: 1,
        parser: parser.into(),
        content: crate::model::made_up_formats::PAGE,
        url: Some("https://a.example/p?after=redirect".into()),
        storage_key: "d/1".into(),
        charset: Some("utf-8".into()),
        formats,
        deadline_at_ms: 30_000,
        snapshots: Vec::new(),
    }
}

#[test]
fn a_win_sets_one_parse_per_parsers_share_of_its_document() {
    use crate::model::made_up_formats::{PAGE, TEXT_A, TEXT_B};

    let conversions = vec![
        Conversion {
            parser: "parser-a".into(),
            content: PAGE,
            formats: vec![TEXT_A.format],
        },
        Conversion {
            parser: "parser-b".into(),
            content: PAGE,
            formats: vec![TEXT_B.format],
        },
    ];
    let document = StoredDocument {
        sheets: Vec::new(),
        content: PAGE,
        storage_key: "d/1".into(),
        size: 9,
        charset: Some("utf-8".into()),
        snapshots: Vec::new(),
    };
    let offers = parse_offers(&spec(30_000), &won_step(1), &document, &conversions);
    assert_eq!(offers.len(), 2);
    assert_eq!(offers[0].pool, pool::parses("parser-a"));
    assert_eq!(offers[1].pool, pool::parses("parser-b"));
    assert_eq!(
        offers[1].item,
        PoolItem {
            id: format!("{}:1", Uuid::from_u128(7)),
            tag: None,
        },
        "named by the step whose document it reads, untagged"
    );
    assert_eq!(offers[0].spec, parse("parser-a", vec![TEXT_A.format]));
    assert_eq!(offers[1].spec, parse("parser-b", vec![TEXT_B.format]));
    assert!(parse_offers(&spec(30_000), &won_step(1), &document, &[]).is_empty());
}

#[test]
fn a_claimed_parse_is_built_from_its_task_and_one_that_does_not_read_says_why() {
    use crate::model::made_up_formats::TEXT_A;

    let p = parse("parser-a", vec![TEXT_A.format]);
    let id = format!("{}:1", spec(30_000).id);
    let live = |parse: &str| {
        HashMap::from([
            (
                fields::SPEC.to_string(),
                serde_json::to_string(&spec(30_000)).unwrap(),
            ),
            (
                fields::PLAN.to_string(),
                serde_json::to_string(&plan()).unwrap(),
            ),
            (fields::parse("parser-a"), parse.to_string()),
        ])
    };
    let read = serde_json::to_string(&p).unwrap();
    let Work::Read(picked) = picked_parse(&id, "parser-a", live(&read), true) else {
        panic!("read")
    };
    assert_eq!(picked.spec, p);
    assert!(picked.canceled);
    assert_eq!(picked.context.formats, spec(30_000).formats);
    assert_eq!(
        picked.context.site().and_then(|s| s.template.as_deref()),
        Some("tpl_1")
    );
    assert!(matches!(
        picked_parse(&id, "parser-a", HashMap::new(), false),
        Work::Gone
    ));
    let unread = |work: Work<PickedParse>| match work {
        Work::Unread(why) => why,
        _ => panic!("read"),
    };
    assert!(
        unread(picked_parse(&id, "parser-b", live(&read), false))
            .ends_with("its task set no parse for parser parser-b")
    );
    assert!(
        unread(picked_parse(&id, "parser-a", live("{"), false)).starts_with("parse:parser-a: ")
    );
}
