//! A parse is picked from its parser's pool, read with what its task asks, made, and its record
//! written into its task once its formats are stored, whatever happened.

use std::sync::Arc;

use nr_shared::cancel::CancelSignal;
use nr_shared::model::{
    FailureReason, Format, StepRecord, StoredDocument, TaskSpec, Timings, Verdict,
};
use nr_shared::pool::Picked;
use nr_shared::tasks::{Counters, Once, StepStart};
use nr_shared::time::Clock;
use nr_testing::formats::{TEXT_A, TEXT_B};
use nr_testing::kinds::light_a;
use nr_testing::tasks::MemoryTaskStore;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::interfaces::Parser;
use crate::services::parses::sample::{
    CHARSET, Echo, GoesOn, NOW, PAGE, STEP, context, document_key, pipeline, plan, spec,
};
use crate::services::parses::worker::Blobs;

/// The parse service over a task its step won, with what the tests observe.
struct Rig {
    parses: Arc<Parses>,
    tasks: Tasks,
    cancels: CancelRegistry,
    blobs: Blobs,
    spec: TaskSpec,
}

/// Its step's report: a whole page, its document stored for the echo parser, nothing of its own
/// asked of it.
fn step_record(spec: &TaskSpec) -> StepRecord {
    StepRecord {
        notes: Vec::new(),
        task_id: spec.id,
        step_id: STEP,
        scraper: light_a(),
        instance: "light-a-1".into(),
        claimed_at_ms: NOW,
        url: spec.url.clone().unwrap(),
        site: plan(&spec.formats).site,
        proxy_id: None,
        site_token: None,
        state: nr_shared::model::RouteState::New,
        identity: None,
        http_status: Some(200),
        verdict: Some(Verdict::whole()),
        page_opened: true,
        passed_check: None,
        stopped_on: None,
        failure: None,
        timings: Timings::default(),
        bytes: PAGE.len() as u64,
        traffic_bytes: 0,
        artifacts: Vec::new(),
        document: Some(StoredDocument {
            sheets: Vec::new(),
            content: nr_testing::formats::PAGE,
            storage_key: document_key(spec.id),
            size: PAGE.len() as u64,
            charset: Some(CHARSET.into()),
            snapshots: Vec::new(),
        }),
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        late: None,
        served_from: None,
    }
}

/// A task asking for `formats` (each the echo parser's), won by its step, whose win set the echo
/// parser's parse.
async fn won(parser: Arc<dyn Parser>, formats: Vec<Format>, lost: bool) -> Rig {
    let tasks = Tasks::new(Arc::new(MemoryTaskStore::default()), Clock::simulated(NOW));
    let spec = spec(Clock::simulated(NOW).new_id(), formats);
    let plan = plan(&spec.formats);
    tasks.create(&spec, NOW).await.unwrap();
    let planned = tasks
        .planned(&spec, &plan, 0, Counters::default(), NOW)
        .await
        .unwrap();
    assert_eq!(planned, Once::Now);
    let start = StepStart {
        spec: Some(spec.clone()),
        plan: Some(plan),
        canceled: false,
        background: false,
    };
    tasks
        .step_finished(&start, &step_record(&spec), NOW)
        .await
        .unwrap();
    let (pipeline, blobs) = pipeline(parser).await;
    if !lost {
        blobs.place(&document_key(spec.id), PAGE);
    }
    let cancels = CancelRegistry::new();
    let parses = Arc::new(Parses::new(
        pipeline,
        tasks.clone(),
        cancels.clone(),
        "parser-echo-1".into(),
    ));
    Rig {
        parses,
        tasks,
        cancels,
        blobs,
        spec,
    }
}

impl Rig {
    /// The parse the win set, as the task holds it.
    async fn parse(&self) -> nr_shared::tasks::Parse {
        let task = self.tasks.snapshot(self.spec.id).await.unwrap().unwrap();
        assert_eq!(task.parses.len(), 1, "the win set one parse");
        task.parses[0].clone()
    }

    /// The parse as a claim reads it, cancelled or not.
    async fn picked(&self, canceled: bool) -> PickedParse {
        PickedParse {
            spec: self.parse().await.spec,
            context: context(&self.spec),
            canceled,
        }
    }

    /// The record its parse holds, if any.
    async fn record(&self) -> Option<ParseRecord> {
        self.parse().await.record
    }
}

#[tokio::test]
async fn a_parse_picked_from_its_pool_is_made_stored_and_recorded() {
    let rig = won(Arc::new(Echo), vec![TEXT_A.format, TEXT_B.format], false).await;
    let shutdown = CancellationToken::new();
    let (done, mut handled) = mpsc::unbounded_channel();
    let picker = tokio::spawn({
        let (tasks, parses, shutdown) = (rig.tasks.clone(), rig.parses.clone(), shutdown.clone());
        async move {
            tasks
                .pick_parses(
                    "echo",
                    nr_testing::machine::places(2),
                    shutdown,
                    move |picked: Picked<PickedParse>| {
                        let (parses, done) = (parses.clone(), done.clone());
                        async move {
                            let handled = parses.handle(picked.work, picked.claimed_at_ms).await;
                            done.send(handled).unwrap();
                            handled
                        }
                    },
                )
                .await;
        }
    });
    assert_eq!(handled.recv().await, Some(Handled::Removed));
    shutdown.cancel();
    picker.await.unwrap();

    let record = rig.record().await.expect("the parse recorded");
    assert_eq!(record.failure, None);
    let made: Vec<Format> = record.artifacts.iter().map(|a| a.format.clone()).collect();
    assert_eq!(made, vec![TEXT_A.format, TEXT_B.format]);
    assert_eq!(
        (record.parser.as_str(), record.instance.as_str()),
        ("echo", "parser-echo-1")
    );
    // Its formats are stored before its record is written, by the keys the record names.
    let echo = |format: &str| format!("{format}:{CHARSET}:<p>x</p>").into_bytes();
    assert_eq!(rig.blobs.ending("/3/text-a.txt").unwrap(), echo("text-a"));
    assert_eq!(rig.blobs.ending("/3/text-b.json").unwrap(), echo("text-b"));
    for artifact in &record.artifacts {
        assert!(
            rig.blobs
                .stored()
                .iter()
                .any(|(key, _)| *key == artifact.storage_key),
            "{artifact:?}"
        );
    }
}

#[tokio::test]
async fn a_parse_cancelled_before_its_claim_is_not_begun() {
    let rig = won(Arc::new(Echo), vec![TEXT_A.format], false).await;
    let handled = rig.parses.handle(rig.picked(true).await, NOW).await;
    assert_eq!(handled, Handled::Done);
    assert!(rig.blobs.stored().is_empty());
    assert!(
        rig.record().await.is_none(),
        "its end is the task's to record"
    );
}

#[tokio::test]
async fn a_parse_cancelled_while_it_converts_stops_and_is_recorded_cancelled() {
    let (parser, started, told) = GoesOn::new();
    let rig = won(Arc::new(parser), vec![TEXT_A.format], false).await;
    let picked = rig.picked(false).await;
    let run = tokio::spawn({
        let parses = rig.parses.clone();
        async move { parses.handle(picked, NOW).await }
    });
    started.await.unwrap();
    rig.cancels.cancel(CancelSignal {
        task_id: rig.spec.id,
        step_id: STEP,
    });
    assert_eq!(run.await.unwrap(), Handled::Removed);
    told.await.expect("the conversion told to stop");
    let failure = rig.record().await.and_then(|r| r.failure).expect("failed");
    assert_eq!(failure.reason, FailureReason::Canceled);
    assert!(rig.blobs.stored().is_empty());
}

#[tokio::test]
async fn a_parse_whose_document_is_not_on_the_worker_is_recorded_failed() {
    let rig = won(Arc::new(Echo), vec![TEXT_A.format], true).await;
    let handled = rig.parses.handle(rig.picked(false).await, NOW).await;
    assert_eq!(handled, Handled::Removed);
    let record = rig.record().await.expect("the parse recorded");
    assert!(record.artifacts.is_empty());
    let failure = record.failure.expect("failed");
    assert_eq!(failure.reason, FailureReason::Storage);
    assert!(
        failure.message.starts_with("the document was not read"),
        "{failure:?}"
    );
    assert!(rig.blobs.stored().is_empty());
}
