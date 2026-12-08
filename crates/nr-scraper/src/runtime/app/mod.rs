mod reach;
mod seeds;
mod start;

use std::sync::Arc;

use crate::actions::{Acting, Programs};
use crate::judge::seed::{JudgeSeed, block_lists};
use crate::judge::{Judge, Limits};
use nr_shared::cancel::CancelRegistry;
use nr_shared::http::internal_client;
use nr_shared::machine::Capacity;
use nr_shared::model::ScraperStatus;
use nr_shared::pool::Picked;
use nr_shared::producer::{Declaration, OutputStore};
use nr_shared::registry::{Changes, Registration, spawn_heartbeat};
use nr_shared::seed;
use nr_shared::site::HeldCleaner;
use nr_shared::storage::WorkerClient;
use nr_shared::stores::Stores;
use nr_shared::tasks::PickedStep;
use tokio_util::sync::CancellationToken;

use crate::engine::{Equipment, ResourceStore, ScrapeEngine};
use crate::runtime::config::RuntimeConfig;
use crate::runtime::services::bundles::BundleCache;
use crate::runtime::services::document::DocumentService;
use crate::runtime::services::steps::{Fetch, Reporter, Runner, StepRunner};
use crate::runtime::services::templates::TemplateFiler;

use self::reach::{Reached, pick_while_reached};
use self::seeds::{JudgeAndPrograms, names};

pub use self::start::Scraper;

/// Run a scraper service of the kind `cfg.scraper` until `shutdown` is cancelled (at SIGINT/SIGTERM,
/// or whenever else the assembly stops serving): [`Scraper::serve`].
///
/// # Errors
/// When it cannot start: Valkey cannot be reached.
async fn run(
    cfg: RuntimeConfig,
    engine: impl ScrapeEngine,
    shutdown: CancellationToken,
) -> anyhow::Result<()> {
    let engine: Arc<dyn ScrapeEngine> = Arc::new(engine);
    let kind = cfg.scraper.clone();
    let declaration = engine.declaration();
    let steps = engine.concurrency();
    let held = cfg.sizes.held;
    tracing::info!(
        machine = %cfg.machine,
        share = cfg.memory_share.get(),
        sizes = %cfg.sizes,
        "sized from the machine"
    );
    let stores = Stores::connect(&cfg.infra).await?;
    let tasks = stores.tasks();

    let seeds = stores.seeds();
    let (cleaner, url_rules) = HeldCleaner::hold(seeds.clone()).await?;
    let (set, judge_version) = seed::Held::<JudgeSeed>::load(&seeds).await?;
    let judge = Judge::new(set, Limits::default(), Arc::new(cleaner), stores.clock());
    let lists = block_lists::hold(seeds.clone(), judge.clone()).await;
    let (programs, programs_version) = Programs::load(&seeds).await?;
    let solvers = engine.solvers();
    names(&judge.set(), &programs.now(), &solvers).map_err(anyhow::Error::msg)?;
    // The engine acts with the programs as they are kept, and its own solver units.
    let acting = Acting::new(programs.clone(), solvers.clone());
    // A new set of either kind is taken only while the programs and the units name what the judge's
    // set declares.
    seed::follow(
        seeds.as_ref(),
        vec![
            Box::new(JudgeAndPrograms::new(
                seeds.clone(),
                (judge.clone(), judge_version),
                (programs, programs_version),
                solvers,
            )),
            Box::new(lists),
            url_rules,
        ],
        shutdown.clone(),
    )
    .await;

    // Its warm origins and its steps are what it registers as its status, while its engine's tool
    // is reached.
    let changes = engine.warm_changes();
    let cancels = CancelRegistry::telling(changes.clone(), steps.clone());
    tasks.follow_cancels(cancels.clone(), shutdown.clone());
    tell_moves(&steps, changes.clone(), shutdown.clone());
    let (reached, reach) = Reached::new(engine.clone());
    spawn_heartbeat(
        stores.registry(),
        registration(&cfg, &steps, &declaration, &engine, &cancels),
        reached,
        changes,
        shutdown.clone(),
    );
    tracing::info!(
        kind = kind.as_str(), accepts = ?declaration.accepts, outputs = %nr_shared::model::Format::join(&declaration.output_names()),
        steps = steps.current(), instance = %cfg.instance, "scraper started"
    );

    let worker = WorkerClient::new(internal_client()?, &cfg.infra.worker_url);
    // What the engine judges, acts and keeps by, given with every step.
    let equipment = Equipment {
        judge: judge.clone(),
        acting,
        store: Arc::new(ResourceStore::new(
            stores.resources(),
            Arc::new(worker.clone()),
            held.resources,
            stores.clock(),
        )),
    };
    let templates = TemplateFiler::new(
        stores.templates(),
        stores.clock(),
        cfg.sizes.filings.clone(),
    );
    let work = Fetch {
        engine: engine.clone(),
        scraper: kind.clone(),
        kinds: declaration.kinds().to_vec(),
        equipment,
        documents: DocumentService {
            declaration,
            output: OutputStore::new(worker.clone()),
        },
        worker,
        sessions: BundleCache::new(held.bundles),
        templates,
        clock: stores.clock(),
    };
    let reporter = Reporter::new(tasks.clone());
    let by = Runner {
        scraper: kind.clone(),
        instance: cfg.instance.clone(),
    };
    let runner = StepRunner::new(
        by,
        Arc::new(work),
        Arc::new(reporter),
        cancels,
        stores.clock(),
    );

    // The warm routes' steps set for this instance alone (tagged with its id) are taken first, then
    // the untagged; none while its engine's tool is not reached.
    let own = vec![cfg.instance.clone()];
    pick_while_reached(reach, shutdown.clone(), |picking| {
        let (tasks, kind, steps, own, runner) = (
            tasks.clone(),
            kind.clone(),
            steps.clone(),
            own.clone(),
            runner.clone(),
        );
        async move {
            tasks
                .pick_steps(
                    &kind,
                    steps,
                    move || own.clone(),
                    picking,
                    move |picked: Picked<PickedStep>| {
                        let runner = runner.clone();
                        async move { runner.handle(picked.work, picked.claimed_at_ms).await }
                    },
                )
                .await;
        }
    })
    .await;

    engine.shutdown().await;
    Ok(())
}

/// Tell `changes` each time the steps it runs at once move, until `shutdown`.
fn tell_moves(steps: &Capacity, changes: Changes, shutdown: CancellationToken) {
    let mut moved = steps.changes();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                told = moved.changed() => match told {
                    Ok(()) => changes.changed(),
                    Err(_) => return,
                },
            }
        }
    });
}

/// The registration as it is now, with live status: the steps it runs at once as its load moves
/// them.
fn registration(
    cfg: &RuntimeConfig,
    steps: &Capacity,
    declaration: &Declaration,
    engine: &Arc<dyn ScrapeEngine>,
    cancels: &CancelRegistry,
) -> impl Fn() -> Registration + Send + 'static {
    let (kind, instance, declaration, engine, cancels, steps) = (
        cfg.scraper.clone(),
        cfg.instance.clone(),
        declaration.clone(),
        engine.clone(),
        cancels.clone(),
        steps.clone(),
    );
    move || Registration::Scraper {
        instance: instance.clone(),
        scraper: kind.clone(),
        declaration: declaration.clone(),
        status: ScraperStatus {
            warm: engine.warm(),
            active: cancels.active_steps() as u32,
            capacity: steps.current() as u32,
        },
    }
}
