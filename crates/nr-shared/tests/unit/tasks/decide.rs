use crate::model::made_up_formats::{DOC, PAGE, SHEET, TEXT_A};
use crate::model::made_up_kinds::{heavy_a, light_a};
use crate::model::{
    Answer, Artifact, Ended, Format, GivenUpStep, LiveState, NotMade, Plan, ScraperKind, SiteKeys,
    StepId, StoredDocument, TaskEnd, TaskId, Verdict,
};
use crate::producer::{Assignment, Conversion};
use crate::tasks::Parse;

use super::*;

/// A step whose own share is the document, and parser `parser-a`'s share the text made of it.
fn step(id: StepId, kind: ScraperKind) -> Step {
    Step {
        sheets: false,
        id,
        scraper: kind,
        class: crate::model::EngineClass::Light,
        late_after_ms: None,
        exit_late_after_ms: None,
        proxy: None,
        route: crate::model::Route::New,
        capture_session: false,
        timeout_ms: 1_000,
        offered_at_ms: 0,
        work: Assignment {
            own: vec![DOC.format],
            conversions: vec![Conversion {
                parser: "parser-a".into(),
                content: PAGE,
                formats: vec![TEXT_A.format],
            }],
        },
    }
}

/// The routes the task set: step 0 light, the others heavy.
fn route(id: StepId) -> Step {
    match id {
        0 => step(0, light_a()),
        _ => step(id, heavy_a()),
    }
}

fn fail(reason: FailureReason) -> Failure {
    Failure::new(reason, reason.as_str())
}

const NOW: u64 = 1_000;
const DEADLINE: u64 = 10_000;

fn spec() -> TaskSpec {
    let mut spec = super::super::items::sample::spec(DEADLINE);
    spec.formats = vec![DOC.format, TEXT_A.format];
    spec
}

/// The task set the routes `steps`, and `failed` of them failed (each given up with its failure).
fn task(steps: &[StepId], failed: &[(StepId, Failure)]) -> TaskSnapshot {
    TaskSnapshot {
        spec: spec(),
        status: Some(LiveState::Running),
        plan: Some(Plan {
            site: SiteKeys {
                origin: "https://a.example".into(),
                template: None,
            },
            steps: steps.iter().map(|id| route(*id)).collect(),
            heard: Vec::new(),
            late: None,
            planned_at_ms: 0,
            notes: Vec::new(),
            site_actions: None,
        }),
        planned: 1,
        ends: failed.len() as u64,
        result: None,
        attempts: Vec::new(),
        given_up: failed
            .iter()
            .map(|(step_id, failure)| GivenUpStep {
                step_id: *step_id,
                failure: failure.clone(),
            })
            .collect(),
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
fn a_route_that_failed_for_its_address_ends_nothing() {
    for not_whole in [
        fail(FailureReason::Timeout),
        fail(FailureReason::HttpStatus),
        fail(FailureReason::NotWhole),
        fail(FailureReason::Blocked),
        // A host the exit could not resolve: another exit may.
        fail(FailureReason::ExitDns),
    ] {
        assert!(ended(&task(&[0, 1], &[(0, not_whole.clone())])).is_none());
        let both = task(&[0, 1], &[(0, not_whole.clone()), (1, not_whole)]);
        assert!(ended(&both).is_none(), "the planner weighs the routes left");
    }
}

/// The reasons table's rows that end a task.
#[test]
fn the_requests_own_error_a_host_unknown_and_a_body_too_large_end_the_task() {
    for reason in [
        FailureReason::NoSuchPage,
        FailureReason::NoSuchHost,
        FailureReason::ActionMisfit,
        FailureReason::TooLarge,
    ] {
        let (failure, why) = ended(&task(&[0, 1], &[(1, fail(reason))]))
            .unwrap_or_else(|| panic!("expected failure for {reason:?}"));
        assert_eq!(failure.reason, reason);
        let expected = if reason == FailureReason::TooLarge {
            TaskEnd::TooLarge
        } else {
            TaskEnd::Request
        };
        assert_eq!(why, expected);
        assert_eq!(failure.message, format!("heavy-a: {}", reason.as_str()));
    }
}

#[test]
fn the_task_fails_with_the_last_step_whose_failure_ends_it() {
    let t = task(
        &[0, 1, 2],
        &[
            (0, fail(FailureReason::NoSuchHost)),
            (1, fail(FailureReason::Blocked)),
            (2, fail(FailureReason::TooLarge)),
        ],
    );
    let (failure, why) = ended(&t).expect("ended");
    assert_eq!(failure.reason, FailureReason::TooLarge);
    assert_eq!(failure.message, "heavy-a: too_large (3 steps failed)");
    assert_eq!(why, TaskEnd::TooLarge);
}

#[test]
fn a_steps_reported_failure_counts_as_its_given_up_one_does() {
    let mut t = task(&[0, 1], &[]);
    let mut o: StepRecord = step_record(Vec::new(), None);
    o.failure = Some(fail(FailureReason::NoSuchHost));
    t.attempts.push(o);
    let (failure, _) = ended(&t).expect("ended");
    assert_eq!(failure.message, "light-a: no_such_host");
}

#[test]
fn the_second_step_lost_with_its_scraper_ends_the_task() {
    let lost = || {
        Failure::new(FailureReason::Lost, "lost")
            .waiting_on(crate::model::WaitedOn::Step { scraper: heavy_a() })
    };
    let one = task(&[0, 1], &[(0, lost()), (1, fail(FailureReason::Blocked))]);
    assert!(ended(&one).is_none());
    let two = task(
        &[0, 1, 2],
        &[(0, lost()), (1, fail(FailureReason::Blocked)), (2, lost())],
    );
    let (failure, why) = ended(&two).expect("ended");
    assert_eq!(failure.reason, FailureReason::Lost);
    assert_eq!(why, TaskEnd::Lost);
    assert_eq!(
        failure.message,
        "the task lost its scraper 2 times: it may be what takes a scraper down"
    );
}

#[test]
fn a_task_whose_traffic_is_spent_fails_saying_by_how_much() {
    let mut t = task(
        &[0, 1],
        &[
            (0, fail(FailureReason::Blocked)),
            (1, fail(FailureReason::Blocked)),
        ],
    );
    t.traffic_bytes = super::super::TRAFFIC_LIMIT_BYTES - 1;
    assert!(ended(&t).is_none());
    t.traffic_bytes = 70_000_000;
    let (failure, why) = ended(&t).expect("ended");
    assert_eq!(failure.reason, FailureReason::UsageLimit);
    assert_eq!(why, TaskEnd::Traffic);
    assert_eq!(
        failure.message,
        "the task reached its limit of traffic: 70000000 bytes sent and received through the exits, of 67108864"
    );
}

fn artifact(format: Format, key: &str) -> Artifact {
    Artifact {
        format,
        storage_key: key.into(),
        size: 1,
        content_type: "text/plain".into(),
    }
}

fn step_record(artifacts: Vec<Artifact>, verdict: Option<Verdict>) -> StepRecord {
    serde_json::from_value(serde_json::json!({
        "task_id": TaskId::from_u128(7), "step_id": 0, "kind": "light-a",
        "url": "https://a.example/", "site": {"origin": "https://a.example", "template": null},
        "proxy_id": null, "state": "new", "http_status": 200, "failure": null,
        "timings": {"ttfb_ms": null, "fetch_ms": null, "total_ms": 1}, "bytes": 1,
        "session_captured": null,
    }))
    .map(|mut o: StepRecord| {
        o.artifacts = artifacts;
        o.verdict = verdict;
        o
    })
    .unwrap()
}

fn document() -> StoredDocument {
    StoredDocument {
        sheets: Vec::new(),
        content: PAGE,
        storage_key: "d/doc".into(),
        size: 1,
        charset: Some("utf-8".into()),
        snapshots: Vec::new(),
    }
}

/// A whole page with its own share and the document its parser is handed.
fn whole() -> StepRecord {
    let mut o = step_record(vec![artifact(DOC.format, "a/doc")], Some(Verdict::whole()));
    o.document = Some(document());
    o
}

#[test]
fn a_success_is_whole_or_it_is_a_failure_of_who_fell_short() {
    let (spec, s) = (spec(), step(0, light_a()));
    let shares = delivered(&spec, &s, &whole()).expect("whole");
    assert_eq!(shares, s.work.conversions, "the parsers' shares");

    let short = |o: StepRecord| delivered(&spec, &s, &o).unwrap_err();
    let mut no_document = whole();
    no_document.document = None;
    let f = short(no_document);
    assert_eq!(f.reason, FailureReason::Engine);
    assert!(
        f.message.contains("text-a made or not made 0 times"),
        "{}",
        f.message
    );
    let mut other_document = whole();
    other_document.document = Some(StoredDocument {
        content: SHEET,
        ..document()
    });
    assert!(delivered(&spec, &s, &other_document).is_err());
    let mut none = whole();
    none.artifacts.clear();
    assert!(
        short(none)
            .message
            .contains("doc-a made or not made 0 times")
    );
    let mut twice = whole();
    twice.artifacts.push(artifact(DOC.format, "a/doc2"));
    assert!(short(twice).message.contains("reported 2 doc-a artifacts"));
    // The parser's share is not the step's to make.
    let mut extra = whole();
    extra.artifacts.push(artifact(TEXT_A.format, "a/text"));
    assert!(short(extra).message.contains("its own share being none"));
    let mut unjudged = whole();
    unjudged.verdict = None;
    assert!(delivered(&spec, &s, &unjudged).is_err());
    let mut not_whole = whole();
    let mut verdict = Verdict::whole();
    verdict.means = Some(crate::model::Means::Incomplete);
    not_whole.verdict = Some(verdict);
    assert!(delivered(&spec, &s, &not_whole).is_err());
}

#[test]
fn a_format_no_one_was_given_is_the_services_fault() {
    let mut spec = spec();
    spec.formats.push(Format::from_static("other"));
    let f = delivered(&spec, &step(0, light_a()), &whole()).unwrap_err();
    assert_eq!(f.reason, FailureReason::Internal);
    assert!(f.message.contains("no one to make other"), "{}", f.message);
}

#[test]
fn the_sites_own_404_is_a_success_and_no_other_page_not_whole() {
    use crate::model::Means;
    let (spec, s) = (spec(), step(0, light_a()));
    let judged = |means, status, answer| {
        let mut verdict = Verdict::whole();
        verdict.means = Some(means);
        verdict.rule = Some("r".into());
        let mut o = whole();
        o.verdict = Some(verdict);
        o.http_status = Some(status);
        o.answer = answer;
        o
    };
    // The judge's answer, as the step recorded it.
    let answer = judged(Means::NotFound, 404, Some(Answer::NotFound));
    assert!(answer.sites_answer() && !answer.whole());
    assert!(delivered(&spec, &s, &answer).is_ok());
    // It delivers what was requested like any success.
    let mut short = judged(Means::NotFound, 404, Some(Answer::NotFound));
    short.artifacts.pop();
    assert!(delivered(&spec, &s, &short).is_err());
    for (means, status) in [
        (Means::NotFound, 200),
        (Means::NotFound, 410),
        (Means::Refused, 404),
        (Means::Challenged, 404),
    ] {
        let o = judged(means, status, None);
        assert!(!o.sites_answer(), "{means:?} {status}");
        assert!(delivered(&spec, &s, &o).is_err(), "{means:?} {status}");
    }
}

fn parse_spec(parser: &str, formats: Vec<Format>) -> ParseSpec {
    ParseSpec {
        sheets: Vec::new(),
        task_id: TaskId::from_u128(7),
        step_id: 0,
        parser: parser.into(),
        content: PAGE,
        url: Some("https://a.example/".into()),
        storage_key: "d/doc".into(),
        charset: Some("utf-8".into()),
        formats,
        deadline_at_ms: DEADLINE,
        snapshots: Vec::new(),
    }
}

fn record(parser: &str, artifacts: Vec<Artifact>, failure: Option<Failure>) -> ParseRecord {
    ParseRecord {
        step_id: 0,
        parser: parser.into(),
        instance: "parser-1".into(),
        artifacts,
        duration_ms: 3,
        failure,
    }
}

#[test]
fn a_parse_that_reports_less_than_asked_of_it_failed_its_parser_blamed() {
    let p = parse_spec("parser-a", vec![TEXT_A.format]);
    let exact = record("parser-a", vec![artifact(TEXT_A.format, "t")], None);
    assert!(parsed(&p, exact).ok());
    let failed = record("parser-a", Vec::new(), Some(Failure::internal("broke")));
    assert_eq!(
        parsed(&p, failed).failure,
        Some(Failure::internal("broke")),
        "its own failure kept"
    );
    for (artifacts, says) in [
        (Vec::new(), "with no text-a artifact"),
        (
            vec![artifact(TEXT_A.format, "t"), artifact(TEXT_A.format, "u")],
            "with more than one text-a artifact",
        ),
        (
            vec![artifact(TEXT_A.format, "t"), artifact(DOC.format, "d")],
            "not asked of it",
        ),
    ] {
        let kept = parsed(&p, record("parser-a", artifacts, None));
        let f = kept.failure.expect("failed");
        assert_eq!(f.reason, FailureReason::Parser);
        assert!(f.message.contains(says), "{}", f.message);
    }
}

/// The task whose step 0 won, with its parse by `parser-a` as recorded.
fn won_task(record: Option<ParseRecord>) -> TaskSnapshot {
    let mut t = task(&[0, 1], &[]);
    t.attempts.push(whole());
    t.winner = Some(0);
    t.parses.push(Parse {
        spec: parse_spec("parser-a", vec![TEXT_A.format]),
        record,
    });
    t
}

#[test]
fn a_task_with_no_winner_is_not_won() {
    assert!(won(&task(&[0, 1], &[]), NOW).is_none());
}

#[test]
fn a_winner_waits_for_its_parses_then_succeeds_with_every_format() {
    assert!(matches!(won(&won_task(None), NOW), Some(Won::Parsing)));
    let text = artifact(TEXT_A.format, "a/text");
    let done = record("parser-a", vec![text.clone()], None);
    let Some(Won::Done(result)) = won(&won_task(Some(done)), NOW) else {
        panic!("done")
    };
    assert_eq!(result.status(), Ended::Success);
    assert_eq!(result.scraper(), Some(&light_a()));
    assert_eq!(result.total_ms(), NOW);
    let keys: Vec<&str> = result
        .artifacts()
        .iter()
        .map(|a| a.storage_key.as_str())
        .collect();
    assert_eq!(
        keys,
        vec!["a/doc", "a/text"],
        "one per format, in its order"
    );
}

#[test]
fn a_winner_whose_parse_failed_fails_with_the_parsers_failure() {
    let failure = Failure::new(FailureReason::Parser, "no main content");
    let broke = record("parser-a", Vec::new(), Some(failure));
    let Some(Won::Done(result)) = won(&won_task(Some(broke)), NOW) else {
        panic!("done")
    };
    assert_eq!(result.status(), Ended::Failed);
    assert!(result.artifacts().is_empty() && result.scraper().is_none());
    let (error, why) = result.failure().expect("its failure");
    assert_eq!(error.reason, FailureReason::Parser);
    assert_eq!(error.message, "parser parser-a: no main content");
    assert_eq!(why, &TaskEnd::Parse);
}

#[test]
fn a_failed_result_says_its_time() {
    let result = failed(&spec(), Failure::internal("why"), TaskEnd::NoRoute, 4_000);
    assert_eq!(result.status(), Ended::Failed);
    assert_eq!(result.total_ms(), 4_000);
    assert_eq!(
        result.failure(),
        Some((&Failure::internal("why"), &TaskEnd::NoRoute))
    );
}

/// What the winner of a reply that is no page could not make of it.
fn not_made(format: &Format) -> NotMade {
    NotMade {
        format: format.clone(),
        why: format!(
            "the reply came as sheet-a (text/csv), and no parser makes {format} of sheet-a"
        ),
    }
}

/// A step whose reply came as a kind no parser reads.
fn of_another_kind() -> StepRecord {
    let mut o = step_record(vec![artifact(DOC.format, "a/doc")], Some(Verdict::whole()));
    o.not_made = vec![not_made(&TEXT_A.format)];
    o
}

#[test]
fn a_format_not_made_of_what_came_is_said_with_why_and_the_rest_delivered() {
    let (spec, s) = (spec(), step(0, light_a()));
    let shares = delivered(&spec, &s, &of_another_kind()).expect("delivered");
    assert!(
        shares.is_empty(),
        "no parse is set for a kind no parser reads"
    );
    // A format both made and said not made is no account of it.
    let mut twice = of_another_kind();
    twice.not_made.push(not_made(&DOC.format));
    assert!(delivered(&spec, &s, &twice).is_err());

    let mut t = task(&[0, 1], &[]);
    t.attempts.push(of_another_kind());
    t.winner = Some(0);
    let Some(Won::Done(result)) = won(&t, NOW) else {
        panic!("done")
    };
    let TaskResult::Success {
        artifacts,
        not_made: said,
        ..
    } = *result
    else {
        panic!("a success")
    };
    let keys: Vec<&str> = artifacts.iter().map(|a| a.storage_key.as_str()).collect();
    assert_eq!(keys, vec!["a/doc"]);
    assert_eq!(said, vec![not_made(&TEXT_A.format)]);
}

#[test]
fn a_task_none_of_whose_formats_could_be_made_fails_as_the_users() {
    let mut t = task(&[0], &[]);
    t.spec.formats = vec![TEXT_A.format];
    let mut o = step_record(Vec::new(), Some(Verdict::whole()));
    o.not_made = vec![not_made(&TEXT_A.format)];
    t.attempts.push(o);
    t.winner = Some(0);
    let Some(Won::Done(result)) = won(&t, NOW) else {
        panic!("done")
    };
    assert_eq!(result.status(), Ended::Failed);
    assert!(result.artifacts().is_empty());
    let (error, why) = result.failure().expect("its failure");
    assert_eq!(error.reason, FailureReason::NotMade);
    assert_eq!(why, &TaskEnd::Request);
    // Its message names each format not made, and why.
    assert!(
        error
            .message
            .starts_with("no format asked could be made: text-a: the reply came as sheet-a"),
        "{}",
        error.message
    );
}

#[test]
fn a_deadline_after_the_last_route_ended_is_that_routes_failure_said_so() {
    let t = task(
        &[0, 1],
        &[
            (0, fail(FailureReason::NotWhole)),
            (1, fail(FailureReason::Blocked)),
        ],
    );
    let failure = deadline_after_last_route(&t).expect("nothing pending");
    assert_eq!(failure.reason, FailureReason::Blocked);
    assert_eq!(
        failure.message,
        "the task's deadline passed after its last route ended: blocked"
    );
}

#[test]
fn a_deadline_with_a_route_or_a_parse_pending_or_no_route_ended_is_not_the_last_routes() {
    // A route still out.
    let t = task(&[0, 1], &[(0, fail(FailureReason::Blocked))]);
    assert!(deadline_after_last_route(&t).is_none());
    // No route ended.
    assert!(deadline_after_last_route(&task(&[], &[])).is_none());
    // A parse of the win with no record.
    assert!(deadline_after_last_route(&won_task(None)).is_none());
}
