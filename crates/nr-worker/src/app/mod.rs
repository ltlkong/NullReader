use axum::extract::FromRef;
use nr_shared::held::budget::SiteHoldings;
use nr_shared::lifecycle::shutdown_token;
use nr_shared::machine::{Bytes, Machine};
use nr_shared::stores::Stores;
use nr_shared::tasks::SYNC_TIMETABLE;

use crate::config::Config;
use crate::records;
use crate::routes;
use crate::services::filter_lists::{self, BLOCK, NOTICE};
use crate::services::proxy_pool::{ProxyPool, ProxyService};
use crate::services::seeds::{SeedService, Seeds};
use crate::services::sessions::HeldSessions;
use crate::services::storage::{self, StorageService, StorageSet};
use crate::services::tasks::TaskService;
use crate::services::{retention, sweep, upkeep, wake};

/// What the routes are given: each takes the service it uses.
#[derive(Clone, FromRef)]
pub(crate) struct AppState {
    pub storage: StorageService,
    pub sessions: HeldSessions,
    /// A task's state and detail, read for its caller.
    pub tasks: TaskService,
    /// The seed sets, listed and replaced.
    pub seeds: SeedService,
    /// The proxy seeds, created, read and deleted.
    pub proxies: ProxyService,
}

/// Run the worker configured by `cfg`, sized from `machine`, until told to stop.
///
/// # Errors
/// When Valkey, Postgres migrations, an object store, the seed or proxy seed files, the filter-list
/// downloader or the listener fail to start.
pub async fn run(cfg: Config, machine: Machine) -> anyhow::Result<()> {
    tracing::info!(
        %machine,
        pg_connections = cfg.pg_connections,
        seed_listings = %Bytes(cfg.seed_listings),
        "sized from the machine"
    );
    let shutdown = shutdown_token();
    let stores = Stores::connect(&cfg.infra).await?;
    let clock = stores.clock();
    let Some(db) =
        records::connect_and_migrate(&cfg.postgres_url, cfg.pg_connections, &shutdown).await?
    else {
        return Ok(());
    };

    let objects = StorageSet::build(&cfg.local_storages, cfg.remote_storage.as_ref())?;
    let storage = StorageService::new(objects);
    let sessions = HeldSessions::new(storage.clone(), &stores);
    let proxies = ProxyPool::new(&stores, cfg.proxy_check_url.clone());
    proxies.ensure_local().await?;
    proxies.load_seed_file(&cfg.proxies_file).await?;
    let seeds = Seeds::new(stores.seeds(), &cfg.seeds);
    seeds.start().await?;
    filter_lists::spawn(&stores, &BLOCK, cfg.block_lists.clone(), shutdown.clone())?;
    filter_lists::spawn(&stores, &NOTICE, cfg.notice_lists.clone(), shutdown.clone())?;
    let live = stores.tasks();

    storage::spawn_sync(
        stores.timetable(SYNC_TIMETABLE),
        storage.clone(),
        clock,
        shutdown.clone(),
    );
    sessions.spawn(&stores, shutdown.clone());
    upkeep::spawn(
        stores.timetable(upkeep::TIMETABLE),
        storage.clone(),
        proxies,
        // It drops sessions, and holds none.
        nr_shared::sessions::HeldSessions::new(stores.sessions(), clock, &SiteHoldings::NONE),
        clock,
        shutdown.clone(),
    );
    wake::spawn(&stores, live.clone(), shutdown.clone());
    sweep::spawn(db.clone(), live.clone(), clock, shutdown.clone());
    retention::spawn(
        db.clone(),
        storage.clone(),
        cfg.keep_results,
        clock,
        shutdown.clone(),
    );

    let seed_sets = SeedService::new(stores.seeds(), cfg.seed_listings);
    seed_sets.follow(shutdown.clone()).await;
    let state = AppState {
        storage,
        sessions,
        tasks: TaskService::new(db, live),
        seeds: seed_sets,
        proxies: ProxyService::new(stores.proxies(), clock),
    };
    let app = routes::router(state);
    let listener = nr_shared::http::bind(cfg.addr).await?;
    nr_shared::http::serve(app, listener, shutdown).await?;
    Ok(())
}
