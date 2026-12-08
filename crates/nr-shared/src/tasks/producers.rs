//! What the scrapers and the parsers do with a task: pick its steps and parses, stop those
//! cancelled, and record what each came to; and what a step's record leaves beyond its task.

use std::future::Future;
use std::sync::Arc;

use futures::FutureExt;
use tokio_util::sync::CancellationToken;

use super::Once;
use super::items::parse_offers;
use super::{
    ExitUse, ParseEnd, PickedParse, PickedStep, StepItem, StepStart, Tasks, Traces, Win, decide,
    ends, item_id,
};
use crate::cancel::CancelRegistry;
use crate::error::chain;
use crate::learning;
use crate::machine::Capacity;
use crate::model::{
    Country, Failure, ParseRecord, ParseSpec, Plan, ProxyRef, RouteState, ScraperKind, Step,
    StepId, StepRecord, TaskId, TaskSpec,
};
use crate::pool::{self, Claim, Handled, Picked, PickerConfig};
use crate::producer::Conversion;
use crate::proxy_pool::StepMark;
use crate::stores::{BusError, Heard};

impl Tasks {
    /// Pick the steps of scraper kind `kind` until `shutdown`, `capacity` at a time, each read with
    /// its task.
    pub async fn pick_steps<P, F, Fut>(
        &self,
        kind: &ScraperKind,
        capacity: Capacity,
        prefer: P,
        shutdown: CancellationToken,
        handler: F,
    ) where
        P: Fn() -> Vec<String> + Send + 'static,
        F: Fn(Picked<PickedStep>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Handled> + Send + 'static,
    {
        let pool = pool::steps(kind);
        let backend = self.backend.clone();
        let name = pool.clone();
        let claim: Claim<PickedStep> = Arc::new(move |prefer, max, now_ms| {
            let (backend, name) = (backend.clone(), name.clone());
            async move { backend.claim_steps(&name, &prefer, max, now_ms).await }.boxed()
        });
        let cfg = PickerConfig {
            pool,
            capacity,
            clock: self.clock,
        };
        pool::pick(self.backend.pool(), cfg, claim, prefer, shutdown, handler).await;
    }

    /// Stop the steps and parses cancelled, in `registry`, until `shutdown`.
    pub fn follow_cancels(&self, registry: CancelRegistry, shutdown: CancellationToken) {
        let mut cancels = self.backend.cancels(shutdown);
        let backend = self.backend.clone();
        tokio::spawn(async move {
            while let Some(heard) = cancels.recv().await {
                match heard {
                    Heard::Change(signal) => registry.cancel(signal),
                    Heard::Lost => {}
                    Heard::Subscribed => {
                        let running = registry.running();
                        match backend.stopped(&running).await {
                            Ok(stopped) => running
                                .into_iter()
                                .zip(stopped)
                                .filter(|(_, stopped)| *stopped)
                                .for_each(|(signal, _)| registry.cancel(signal)),
                            Err(err) => tracing::error!(
                                error = %chain(&err),
                                "the work running could not be checked for cancels missed"
                            ),
                        }
                    }
                }
            }
        });
    }

    /// Marks step `step` of task `id` as late ([`Step::late_after_ms`]).
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn late(&self, id: TaskId, step: StepId, now_ms: u64) -> Result<bool, BusError> {
        let told = self.backend.late(id, step, now_ms).await?;
        if told {
            tracing::debug!(task_id = %id, step_id = step, "step late: task handed back");
        }
        Ok(told)
    }

    /// A step finished, whatever the result: `start` is what its claim read of its task.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached, refuses a write, or what it holds of the task
    /// does not decode.
    pub async fn step_finished(
        &self,
        start: &StepStart,
        o: &StepRecord,
        now_ms: u64,
    ) -> Result<Handled, BusError> {
        if start.background {
            let (pool, item) = (pool::steps(&o.scraper), item_id(o.task_id, o.step_id));
            let item = StepItem {
                pool: &pool,
                id: &item,
            };
            let drop = ends::site_token_drop(o);
            self.backend
                .background_reported(o, item, drop.as_ref())
                .await?;
            return Ok(Handled::Removed);
        }
        let Some(spec) = &start.spec else {
            // Already in Postgres and wiped (a late loser), or expired.
            self.gone(o, None, None, now_ms).await;
            return Ok(Handled::Done);
        };
        // A step is set only by a plan's write, so a claim that read no plan or no such step is a
        // code fault.
        let Some(plan) = &start.plan else {
            tracing::error!(task_id = %o.task_id, step_id = o.step_id, "a step's record for a task without a plan");
            return Ok(Handled::Done);
        };
        let Some(step) = plan.step(o.step_id) else {
            tracing::error!(task_id = %o.task_id, step_id = o.step_id, "a step's record for a step its plan does not hold");
            return Ok(Handled::Done);
        };
        if !o.ok() {
            self.failed(spec, plan, step, o, now_ms).await?;
            return Ok(Handled::Removed);
        }
        match decide::delivered(spec, step, o) {
            Ok(conversions) => self.won(spec, plan, step, o, &conversions, now_ms).await?,
            Err(short) => {
                tracing::warn!(task_id = %o.task_id, step_id = o.step_id, message = %short.message, "a success short of the step's share");
                let mut o = o.clone();
                o.failure = Some(short);
                self.failed(spec, plan, step, &o, now_ms).await?;
            }
        }
        Ok(Handled::Removed)
    }

    /// Pick the parses of parser type `parser` until `shutdown`, `capacity` at a time, each read
    /// with its task and its cancel marker ([`pool::pick`]).
    pub async fn pick_parses<F, Fut>(
        &self,
        parser: &str,
        capacity: Capacity,
        shutdown: CancellationToken,
        handler: F,
    ) where
        F: Fn(Picked<PickedParse>) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Handled> + Send + 'static,
    {
        let pool = pool::parses(parser);
        let backend = self.backend.clone();
        let (name, parser) = (pool.clone(), parser.to_string());
        let claim: Claim<PickedParse> = Arc::new(move |_prefer, max, now_ms| {
            let (backend, name, parser) = (backend.clone(), name.clone(), parser.clone());
            async move { backend.claim_parses(&name, &parser, max, now_ms).await }.boxed()
        });
        let cfg = PickerConfig {
            pool,
            capacity,
            clock: self.clock,
        };
        pool::pick(self.backend.pool(), cfg, claim, Vec::new, shutdown, handler).await;
    }

    /// A parse ended, whatever the result.
    ///
    /// # Errors
    /// [`BusError`] when the store cannot be reached or refuses the write.
    pub async fn parse_finished(
        &self,
        parse: &ParseSpec,
        record: &ParseRecord,
        now_ms: u64,
    ) -> Result<Handled, BusError> {
        let record = decide::parsed(parse, record.clone());
        let (pool, item) = (
            pool::parses(&parse.parser),
            item_id(parse.task_id, parse.step_id),
        );
        let end = ParseEnd {
            spec: parse,
            record: &record,
            item: StepItem {
                pool: &pool,
                id: &item,
            },
            now_ms,
        };
        if self.backend.parsed(&end).await? == Once::Now
            && let Some(failure) = &record.failure
        {
            tracing::info!(task_id = %parse.task_id, parser = %parse.parser, message = %failure.message, "parse failed");
        }
        Ok(Handled::Removed)
    }

    /// Step `step` won: win the task if it is the first, setting the parses `conversions` name of
    /// its document.
    async fn won(
        &self,
        spec: &TaskSpec,
        plan: &Plan,
        step: &Step,
        o: &StepRecord,
        conversions: &[Conversion],
        now_ms: u64,
    ) -> Result<(), BusError> {
        // A step with parsers' shares stored their document (`decide::delivered`).
        let parses = match &o.document {
            Some(document) => parse_offers(spec, o, document, conversions),
            None => Vec::new(),
        };
        let (pool, item) = (pool::steps(&step.scraper), item_id(spec.id, step.id));
        // A session whose page met a check first leaves the pool with the win's record, in the same
        // write, as one the site refused leaves with a failure's.
        let dead = dead_session(step, o);
        let win = Win {
            record: o,
            item: StepItem {
                pool: &pool,
                id: &item,
            },
            parses: &parses,
            dead_session: dead,
            now_ms,
        };
        let Some(r) = self.backend.won(&win).await? else {
            self.gone(o, Some(step), Some(spec.country), now_ms).await;
            return Ok(());
        };
        let mut traces = Traces {
            now_ms,
            ..Traces::default()
        };
        // Only a whole page teaches later tasks anything.
        if r.first && o.whole() {
            observe(o, Some(step), Some(spec.country), now_ms, &mut traces);
            success_traces(plan, step, o, r.won, &mut traces);
            if o.state == RouteState::Session
                && dead.is_none()
                && let Some(session) = step.route.session().filter(|s| !s.proven)
            {
                traces.prove_session =
                    Some((plan.site.origin.clone(), session.storage_key.clone()));
            }
        }
        if r.first && r.won {
            tracing::info!(task_id = %spec.id, kind = o.scraper.as_str(), step_id = o.step_id, parses = parses.len(), total_ms = o.timings.total_ms, "step won its task");
        }
        self.leave(traces).await;
        Ok(())
    }

    async fn failed(
        &self,
        spec: &TaskSpec,
        plan: &Plan,
        step: &Step,
        o: &StepRecord,
        now_ms: u64,
    ) -> Result<(), BusError> {
        let failure = o
            .failure
            .clone()
            .unwrap_or_else(|| Failure::internal("step reported no failure detail"));
        // A session the step left dead leaves the pool with the failure's record, in the same
        // write.
        let dead = dead_session(step, o);
        let (pool, item) = (pool::steps(&step.scraper), item_id(spec.id, step.id));
        let item = StepItem {
            pool: &pool,
            id: &item,
        };
        let Some(first) = self
            .backend
            .failed(o, item, &failure, plan, dead, now_ms)
            .await?
        else {
            self.gone(o, Some(step), Some(spec.country), now_ms).await;
            return Ok(());
        };
        if first {
            tracing::debug!(task_id = %spec.id, step_id = o.step_id, "step failed: task handed back");
            let mut traces = Traces {
                now_ms,
                ..Traces::default()
            };
            observe(o, Some(step), Some(spec.country), now_ms, &mut traces);
            self.leave(traces).await;
        }
        Ok(())
    }

    /// A report for a task that is gone: only what it says about the seed and the site is left.
    async fn gone(
        &self,
        o: &StepRecord,
        step: Option<&Step>,
        country: Option<Country>,
        now_ms: u64,
    ) {
        let mut traces = Traces {
            now_ms,
            ..Traces::default()
        };
        observe(o, step, country, now_ms, &mut traces);
        self.leave(traces).await;
    }

    async fn leave(&self, traces: Traces) {
        if traces.is_empty() {
            return;
        }
        if let Err(err) = self.backend.leave(traces).await {
            tracing::error!(error = %chain(&err), "what a step left beyond its task was not kept");
        }
    }
}

/// The storage key of the session `step` carried, when its end, as its record `o` says, leaves it
/// dead ([`ends::session_dies`]).
fn dead_session<'s>(step: &'s Step, o: &StepRecord) -> Option<&'s str> {
    step.route
        .session()
        .filter(|_| ends::session_dies(o.failure.as_ref(), o.passed_check.as_ref()))
        .map(|s| s.storage_key.as_str())
}

/// What a step says beyond its task.
fn observe(
    o: &StepRecord,
    step: Option<&Step>,
    country: Option<Country>,
    now_ms: u64,
    traces: &mut Traces,
) {
    // The plan says which seed and group the step went out through.
    let seed = step
        .and_then(|s| s.proxy.as_ref())
        .filter(|p| Some(&p.id) == o.proxy_id.as_ref());
    traces.learn = learning::counted(
        o,
        step.is_some(),
        country,
        seed.map(ProxyRef::group_key).as_ref(),
    );
    // A step cancelled leaves its mark too: one that went late standing at its exit marks it held
    // up (`ends::exit_mark`).
    if let Some(proxy) = &o.proxy_id
        && let Some(mark) = StepMark::of(o, now_ms)
    {
        let group = seed.map(ProxyRef::group_key);
        traces.mark = Some((proxy.clone(), group, o.site.origin.clone(), mark));
    }
    traces.drop_token = ends::site_token_drop(o);
}

/// What a success teaches the planner for later tasks.
fn success_traces(plan: &Plan, step: &Step, o: &StepRecord, won: bool, traces: &mut Traces) {
    if let Some(proxy) = &step.proxy {
        traces.exit = Some(ExitUse {
            scraper: step.scraper.clone(),
            site: plan.site.clone(),
            proxy: proxy.clone(),
            captured_session: o.session_captured.clone().filter(|_| won),
        });
    }
}
