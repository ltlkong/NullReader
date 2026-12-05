use std::sync::Arc;

use crate::actions::seed::ActionSeed;
use crate::actions::{Acting, Programs, Set, Solvers};
use crate::judge::seed::JudgeSeed;
use crate::judge::{Compiled, Judge, Limits};
use nr_shared::cancel::CancelRegistry;
use nr_shared::clients::{WorkerClient, internal_http};
use nr_shared::machine::Capacity;
use nr_shared::model::ScraperStatus;
use nr_shared::pool::Picked;
use nr_shared::producer::{Declaration, OutputStore};
use nr_shared::registry::{Changes, Registration, spawn_heartbeat};
use nr_shared::seed::{self, HeldSet, SeedKind};
use nr_shared::site::HeldCleaner;
use nr_shared::stores::Stores;
use nr_shared::tasks::PickedStep;
use tokio_util::sync::CancellationToken;

use crate::engine::{Equipment, ResourceStore, ScrapeEngine};
use crate::runtime::config::RuntimeConfig;
use crate::runtime::services::block_lists;
use crate::runtime::services::bundles::BundleCache;
use crate::runtime::services::document::DocumentService;
use crate::runtime::services::steps::{Fetch, Reporter, Runner, StepRunner};
use crate::runtime::services::templates::TemplateFiler;

/// Whether the action `programs` and the engine's solver units name only kinds of check and vendors
/// the judge's `set` declares ([`crate::actions::check_names`]).
fn names(set: &Compiled, programs: &Set, solvers: &Solvers) -> Result<(), String> {
    crate::actions::check_names(
        programs,
        solvers,
        |c| set.declares_check(c),
        |v| set.declares_vendor(v),
    )
}

/// A new set of `kind` that would leave a program or a unit on what the judge's set does not
/// declare.
fn refused(kind: &str, why: &str) {
    tracing::error!(
        kind,
        %why,
        "seed set changed but names what the judge's set does not declare; keeping the one in use"
    );
}

/// Run a scraper service of the kind `cfg.scraper` until `shutdown` is cancelled
/// ([`nr_shared::lifecycle::shutdown_token`]: at SIGINT/SIGTERM, or whenever else the assembly
/// stops serving).
///
/// # Errors
/// When it cannot start: Valkey cannot be reached.
pub async fn run(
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
        share = cfg.memory_share,
        sizes = %cfg.sizes,
        "sized from the machine"
    );
    let stores = Stores::connect(&cfg.infra).await?;
    let tasks = stores.tasks();

    let seeds = stores.seeds();
    let (cleaner, url_rules) = HeldCleaner::hold(seeds.clone()).await?;
    let (set, judge_version) = seed::load::<JudgeSeed>(&seeds).await?;
    tracing::info!(rules = set.len(), version = ?judge_version, "judge seed set loaded");
    let judge = Judge::new(set, Limits::default(), Arc::new(cleaner), stores.clock());
    let lists = block_lists::hold(seeds.clone(), judge.clone()).await;
    let (set, programs_version) = seed::load::<ActionSeed>(&seeds).await?;
    tracing::info!(programs = set.len(), version = ?programs_version, "action programs loaded");
    let solvers = engine.solvers();
    names(&judge.set(), &set, &solvers).map_err(anyhow::Error::msg)?;
    let programs = Programs::new(set);
    // The engine acts with the programs as they are kept, and its own solver units.
    let acting = Acting::new(programs.clone(), solvers.clone());
    // A new set of either kind is taken only while the programs and the units name what the judge's
    // set declares.
    let (into_judge, judge_programs) = (judge.clone(), programs.clone());
    let (into_programs, programs_judge) = (programs, judge.clone());
    let judge_solvers = solvers.clone();
    seed::follow(
        seeds.as_ref(),
        vec![
            Box::new(HeldSet::<JudgeSeed, _>::new(
                seeds.clone(),
                judge_version,
                move |set| match names(&set, &judge_programs.set(), &judge_solvers) {
                    Ok(()) => into_judge.replace(set),
                    Err(why) => refused(JudgeSeed::NAME, &why),
                },
            )),
            Box::new(lists),
            Box::new(HeldSet::<ActionSeed, _>::new(
                seeds.clone(),
                programs_version,
                move |set| match names(&programs_judge.set(), &set, &solvers) {
                    Ok(()) => into_programs.replace(set),
                    Err(why) => refused(ActionSeed::NAME, &why),
                },
            )),
            url_rules,
        ],
        shutdown.clone(),
    )
    .await;

    // Its warm origins and its steps are what it registers as its status.
    let changes = engine.warm_changes();
    let cancels = CancelRegistry::telling(changes.clone(), steps.clone());
    tasks.follow_cancels(cancels.clone(), shutdown.clone());
    tell_moves(&steps, changes.clone(), shutdown.clone());
    spawn_heartbeat(
        stores.registry(),
        registration(&cfg, &steps, &declaration, &engine, &cancels),
        changes,
        shutdown.clone(),
    );
    tracing::info!(
        kind = kind.as_str(), accepts = ?declaration.accepts, outputs = %nr_shared::model::Format::join(&declaration.output_names()),
        steps = steps.current(), instance = %cfg.instance, "scraper registered"
    );

    let warm = engine.clone();
    tokio::spawn(async move { warm.warm_up().await });

    let worker = WorkerClient::new(internal_http(), &cfg.infra.worker_url);
    // What the engine judges, acts and keeps by, given with every step.
    let equipment = Equipment {
        judge: judge.clone(),
        acting,
        store: Some(Arc::new(ResourceStore::new(
            stores.resources(),
            Arc::new(worker.clone()),
            held.resources,
            stores.clock(),
        ))),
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
    // the untagged.
    let own = vec![cfg.instance.clone()];
    tasks
        .pick_steps(
            &kind,
            steps,
            move || own.clone(),
            shutdown.clone(),
            move |picked: Picked<PickedStep>| {
                let runner = runner.clone();
                async move { runner.handle(picked.work, picked.claimed_at_ms).await }
            },
        )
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
