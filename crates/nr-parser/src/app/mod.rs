use std::sync::Arc;

use nr_shared::cancel::CancelRegistry;
use nr_shared::config::instance_id;
use nr_shared::http::internal_client;
use nr_shared::lifecycle::shutdown_token;
use nr_shared::machine::Machine;
use nr_shared::model::Format;
use nr_shared::pool::Picked;
use nr_shared::producer::OutputStore;
use nr_shared::registry::{Always, Changes, Registration, spawn_heartbeat};
use nr_shared::storage::WorkerClient;
use nr_shared::stores::Stores;
use nr_shared::tasks::PickedParse;

use crate::config::Config;
use crate::interfaces::ElementTraces;
use crate::page::Pages;
use crate::parsers::Parsers;
use crate::services::parses::{Parses, Pipeline};

/// Run a parser service configured by `cfg`, sized from `machine`.
///
/// # Errors
/// When Valkey cannot be reached, or the parsers' seed is not stored or does not check.
pub async fn run(cfg: Config, machine: Machine, parsers: Parsers) -> anyhow::Result<()> {
    let instance = instance_id(&format!("parser-{}", parsers.name()));
    let capacity = cfg.parses;
    tracing::info!(
        cores = machine.cores(),
        "parses at once start at the cores and move with the load"
    );
    let shutdown = shutdown_token();
    let stores = Stores::connect(&cfg.infra).await?;

    // The parsers' seed and the notice lists, followed as they change.
    let pages = Pages::start(stores.seeds(), shutdown.clone()).await?;

    let cancels = CancelRegistry::new();
    let tasks = stores.tasks();
    tasks.follow_cancels(cancels.clone(), shutdown.clone());

    let declaration = parsers.declaration().clone();
    let registration = Registration::Parser {
        instance: instance.clone(),
        parser: parsers.name().to_string(),
        declaration: declaration.clone(),
    };
    // What it registers never changes, and it depends on nothing apart from itself.
    spawn_heartbeat(
        stores.registry(),
        move || registration.clone(),
        Always,
        Changes::default(),
        shutdown.clone(),
    );
    let kinds: Vec<&str> = declaration
        .accepted()
        .iter()
        .map(|accepted| accepted.content.as_str())
        .collect();
    tracing::info!(
        parser = parsers.name(), accepts = %kinds.join(","),
        outputs = %Format::join(&declaration.output_names()),
        instance = %instance, "parser registered"
    );

    let worker = WorkerClient::new(internal_client()?, &cfg.infra.worker_url);
    let name = parsers.name();
    let pipeline = Pipeline {
        parsers,
        output: OutputStore::new(worker.clone()),
        worker,
        pages,
        element_traces: ElementTraces::new(stores.element_traces(), stores.clock()),
        clock: stores.clock(),
    };
    let parses = Arc::new(Parses::new(pipeline, tasks.clone(), cancels, instance));
    tasks
        .pick_parses(
            name,
            capacity,
            shutdown,
            move |picked: Picked<PickedParse>| {
                let parses = parses.clone();
                async move { parses.handle(picked.work, picked.claimed_at_ms).await }
            },
        )
        .await;
    Ok(())
}
