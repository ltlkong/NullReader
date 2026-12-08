//! The parses this parser picks from its pool ([`nr_shared::tasks::Tasks::pick_parses`]).

mod work;

/// A task to parse, its parse and the parsers to parse it with, for the tests of this service.
#[cfg(test)]
#[path = "../../../tests/support/services/parses/mod.rs"]
pub(crate) mod sample;
/// The worker's blob route on a loopback port for this service's tests.
#[cfg(test)]
#[path = "../../../tests/support/services/parses/worker.rs"]
pub(crate) mod worker;

#[cfg(test)]
#[path = "../../../tests/unit/services/parses/mod.rs"]
mod tests;

use std::error::Error;
use std::time::Duration;

use nr_shared::cancel::CancelRegistry;
use nr_shared::model::{ParseRecord, ParseSpec};
use nr_shared::pool::Handled;
use nr_shared::retry::{self, Backoff, Bound};
use nr_shared::tasks::{PickedParse, Tasks, lease_end};
use tracing::Instrument;

pub(crate) use self::work::Pipeline;

/// Waits after failed writes of a record: 100 ms doubling up to 2 s, jittered.
const AGAIN_AFTER: Backoff = Backoff::new(Duration::from_millis(100), Duration::from_secs(2));

/// Runs the parses picked and writes each one's record into its task.
pub(crate) struct Parses {
    pipeline: Pipeline,
    tasks: Tasks,
    cancels: CancelRegistry,
    /// This instance's registry id, written with every record.
    instance: String,
}

impl Parses {
    pub(crate) fn new(
        pipeline: Pipeline,
        tasks: Tasks,
        cancels: CancelRegistry,
        instance: String,
    ) -> Self {
        Self {
            pipeline,
            tasks,
            cancels,
            instance,
        }
    }

    /// Run one parse, claimed at `claimed_at_ms`, and write its record once, whatever happens.
    pub(crate) async fn handle(&self, picked: PickedParse, claimed_at_ms: u64) -> Handled {
        let PickedParse {
            spec,
            context,
            canceled,
        } = picked;
        let parser = self.pipeline.parsers.name();
        if canceled {
            tracing::debug!(task_id = %spec.task_id, step_id = spec.step_id, parser, "parse cancelled before it was claimed: not begun");
            return Handled::Done;
        }
        let guard = self.cancels.register(spec.task_id, spec.step_id);
        let made = self
            .pipeline
            .run(&spec, &context, guard.token().clone())
            .await;
        drop(guard);
        let duration_ms = self.tasks.clock().now_ms().saturating_sub(claimed_at_ms);
        let (artifacts, failure) = match made {
            Ok(artifacts) => {
                let formats: Vec<&str> = artifacts.iter().map(|a| a.format.as_str()).collect();
                tracing::info!(task_id = %spec.task_id, step_id = spec.step_id, parser, kind = spec.content.as_str(), ?formats, duration_ms, "parsed");
                (artifacts, None)
            }
            Err(err) => {
                tracing::info!(task_id = %spec.task_id, step_id = spec.step_id, parser, error = %nr_shared::error::chain(&err), duration_ms, "parse did not complete");
                (Vec::new(), Some(err.failure(parser)))
            }
        };
        let record = ParseRecord {
            step_id: spec.step_id,
            parser: parser.to_string(),
            instance: self.instance.clone(),
            artifacts,
            duration_ms,
            failure,
        };
        self.report(&spec, &record).await
    }

    /// Write `record` into its task.
    async fn report(&self, parse: &ParseSpec, record: &ParseRecord) -> Handled {
        let clock = self.tasks.clock();
        let bound = Bound::Before {
            clock,
            at_ms: lease_end(parse.deadline_at_ms),
        };
        let span = tracing::error_span!("report", task_id = %parse.task_id, step_id = parse.step_id, parser = %parse.parser);
        let written = retry::until(AGAIN_AFTER, bound, "writing the parse's record", || async {
            let now = clock.now_ms();
            self.tasks
                .parse_finished(parse, record, now)
                .await
                .map_err(Box::<dyn Error + Send + Sync>::from)
        })
        .instrument(span)
        .await;
        written.unwrap_or_else(|err| {
            tracing::error!(task_id = %parse.task_id, step_id = parse.step_id, parser = %parse.parser, error = %nr_shared::error::chain(&*err), "writing the parse's record failed until its lease end; the parse is given up");
            Handled::Done
        })
    }
}
