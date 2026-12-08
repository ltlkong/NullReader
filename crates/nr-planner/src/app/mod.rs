//! Wiring: build the shared handles once, start what is held and followed, then serve the requests
//! the gateway forwards and take tasks from the task pool, both until the process is told to stop.

use std::sync::Arc;

use nr_shared::http::internal_client;
use nr_shared::learning::HeldLearning;
use nr_shared::lifecycle::shutdown_token;
use nr_shared::machine::Machine;
use nr_shared::proxy_pool::choice::ProxyPool;
use nr_shared::records;
use nr_shared::registry::Directory;
use nr_shared::seed;
use nr_shared::site::{HeldCleaner, UrlCleaner};
use nr_shared::storage::WorkerClient;
use nr_shared::stores::Stores;
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::records::Records;
use crate::routes;
use crate::services::Infra;
use crate::services::batch::BatchService;
use crate::services::intake::{self, Intake};
use crate::services::parent::Making;
use crate::services::planning::{FileKind, PlanningService};
use crate::services::requests::parents::Checking;
use crate::services::requests::waiters::{Waiters, spawn_dispatcher};
use crate::services::requests::{Countries, RequestService};
use crate::services::search::SearchService;
use crate::services::search::apis::SearchApis;
use crate::services::site_walk::SiteWalkService;
use crate::services::sites::HeldSites;
use crate::services::templates::HeldTemplates;

/// Per-process handles shared by all requests.
#[derive(Clone)]
pub(crate) struct AppState {
    pub cfg: Arc<Config>,
    /// Makes a task of each request, and holds a sync one until its answer.
    pub requests: RequestService,
    /// The registry as this process holds it: what the running scrapers and parsers serve.
    pub directory: Directory,
    /// Cleans requested URLs: the URL cleaning rules, held in memory and kept by their changes.
    pub cleaner: Arc<dyn UrlCleaner>,
    /// The kind a crawl's or a map's robots.txt and sitemap files go to.
    pub files: FileKind,
    /// The third parties' search APIs a search may name.
    pub apis: SearchApis,
}

impl AppState {
    /// What a crawl's, a map's, a search's or a batch's request is checked by.
    pub(crate) fn checking(&self) -> Checking<'_> {
        Checking {
            limits: &self.cfg.limits,
            allow_private: self.cfg.allow_private_hosts,
            cleaner: self.cleaner.as_ref(),
            links: &self.cfg.formats.links,
            sitemap: &self.cfg.formats.sitemap,
            selected: &self.cfg.formats.selected,
            apis: &self.apis,
        }
    }
}

/// Run the planner configured by `cfg`, sized from `machine`, until SIGINT/SIGTERM.
///
/// # Errors
/// When Valkey cannot be reached, the Postgres address cannot be read, the URL rules or site
/// actions are missing or invalid, the listener fails, or the answer task panicked.
pub async fn run(cfg: Config, machine: Machine) -> anyhow::Result<()> {
    let shutdown = shutdown_token();
    let held = cfg.held;
    tracing::info!(%machine, share = cfg.memory_share.get(), holdings = %held, pg_connections = cfg.pg_connections, "sized from the machine");
    let capacity = cfg.tasks.clone();
    let stores = Stores::connect(&cfg.infra).await?;
    let db: Arc<dyn Records> = Arc::new(records::connect(&cfg.postgres_url, cfg.pg_connections)?);
    // The planner does not start without the URL cleaning rules.
    let seeds = stores.seeds();
    let (cleaner, rules) = HeldCleaner::hold(seeds.clone()).await?;
    let cleaner: Arc<dyn UrlCleaner> = Arc::new(cleaner);
    let (sites, given) = HeldSites::hold(seeds.clone()).await?;
    let directory = Directory::start(stores.registry(), shutdown.clone()).await;
    let tasks = stores.tasks();
    let infra = Infra {
        sessions: stores.sessions(),
        directory: directory.clone(),
        tasks: tasks.clone(),
        clock: stores.clock(),
    };

    let templates = HeldTemplates::new(stores.templates(), stores.clock(), held.templates);
    let learning = HeldLearning::new(stores.learning(), stores.clock(), held.site.learned);
    let proxies = ProxyPool::new(
        stores.proxies(),
        stores.clock(),
        cfg.proxies.clone(),
        &held.site,
    );
    let healthy = proxies.seeds().clone();
    // A crawl's or a map's robots.txt and sitemap files go to the kind that fetches them alone.
    let files = FileKind::new(cfg.formats.sitemap.clone(), cfg.files_kind.clone());
    let planning = PlanningService::new(
        infra,
        db.clone(),
        templates,
        learning,
        proxies,
        sites,
        &held.site,
        cfg.ladder.clone(),
        files.clone(),
    );
    // A crawl's, a map's or a search's turns read what its children stored, and write a map's or a
    // search's list, through the worker's storage.
    let worker = Arc::new(WorkerClient::new(internal_client()?, &cfg.infra.worker_url));
    // Every parent's children: their addresses written as a request's, each given a scrape's time.
    let making = Making::new(
        cleaner.clone(),
        cfg.allow_private_hosts,
        cfg.limits.deadlines.scrape,
        stores.clock(),
    );
    let site_walk = SiteWalkService::new(
        worker.clone(),
        making.clone(),
        cfg.formats.links.clone(),
        cfg.formats.sitemap.clone(),
    );
    // The third parties' search APIs: none is built, in either product.
    let apis = SearchApis::default();
    let search = SearchService::new(
        worker.clone(),
        making.clone(),
        cfg.formats.selected.clone(),
        apis.clone(),
    );

    // The answer subscription outlives the HTTP shutdown signal.
    let replies = CancellationToken::new();
    let waiters = Waiters::new();
    let dispatcher = spawn_dispatcher(
        &tasks,
        db.clone(),
        &cfg.instance,
        waiters.clone(),
        replies.clone(),
    );
    // A request's country reads the healthy seeds the route choice holds and follows.
    let countries = Countries {
        seeds: healthy,
        use_local: cfg.proxies.use_local,
        default: cfg.default_country,
    };
    // A batch's children's countries are chosen as a scrape's is.
    let batch = BatchService::new(making, countries.clone());
    let requests = RequestService::new(
        db.clone(),
        tasks.clone(),
        waiters.clone(),
        cfg.instance.clone(),
        countries,
        cfg.limits.clone(),
        worker.clone(),
    );
    if cfg.allow_private_hosts {
        tracing::warn!(
            "planner.allow_private_hosts is set: private and loopback targets can be scraped"
        );
    }

    // What planning reads and what a request is checked by are held in memory, kept by the changes
    // their writers publish, before the first task is planned or request taken.
    tokio::join!(
        planning.follow(shutdown.clone()),
        seed::follow(seeds.as_ref(), vec![rules, given], shutdown.clone()),
    );
    let intake = Intake::new(
        tasks,
        Arc::new(planning),
        db,
        worker,
        site_walk,
        search,
        batch,
    );
    let listener = nr_shared::http::bind(cfg.addr).await?;
    tracing::info!(instance = %cfg.instance, addr = %cfg.addr, "planner running");

    let state = AppState {
        cfg: Arc::new(cfg),
        requests,
        directory,
        cleaner,
        files,
        apis,
    };
    let serve = async {
        let served =
            nr_shared::http::serve(routes::router(state), listener, shutdown.clone()).await;
        // A planner that cannot serve stops, saying why.
        shutdown.cancel();
        served
    };
    let (served, ()) = tokio::join!(serve, intake::run(intake, capacity, shutdown.clone()));

    if !waiters.is_empty() {
        tracing::warn!(
            waiting = waiters.len(),
            "stopping with sync requests still registered"
        );
    }
    replies.cancel();
    dispatcher.await?;
    served?;
    Ok(())
}
