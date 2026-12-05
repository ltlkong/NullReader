use std::error::Error;
use std::time::Duration;

use nr_shared::model::{ParseRecord, ParseSpec};
use nr_shared::pool::Handled;
use nr_shared::retry::{self, Backoff, Bound};
use nr_shared::tasks::lease_end;
use tracing::Instrument;

use super::Parses;

/// Waits after failed writes of a record: 100 ms doubling up to 2 s, jittered.
const AGAIN_AFTER: Backoff = Backoff::new(Duration::from_millis(100), Duration::from_secs(2));

impl Parses {
    /// Write `record` into its task.
    pub(super) async fn report(&self, parse: &ParseSpec, record: &ParseRecord) -> Handled {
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
