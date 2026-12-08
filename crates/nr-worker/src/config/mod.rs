//! Worker configuration: the `worker` section of the config file, and what is sized from the
//! machine ([`machine`]).

pub(crate) mod machine;
mod storage;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nr_shared::config::{ConfigFile, InfraConfig, ResultsSection, Section};
use nr_shared::machine::Machine;
use nr_shared::seed::{SetDir, check_sets, fetched, is_valid_name};
use serde::Deserialize;
use url::Url;

pub(crate) use storage::StorageConfig;

/// The worker's configuration, loaded from the config file.
#[derive(Debug, Clone)]
pub struct Config {
    /// The top-level keys every service shares.
    pub infra: InfraConfig,
    pub(crate) postgres_url: String,
    pub(crate) addr: SocketAddr,
    /// Its Postgres pool's connections ([`machine::pg_connections`]).
    pub(crate) pg_connections: u32,
    /// The bytes the seed kinds' listings may weigh ([`machine::seed_listings`]).
    pub(crate) seed_listings: u64,
    /// What it does at once ([`machine::at_once`]).
    pub(crate) at_once: machine::AtOnce,
    pub(crate) local_storages: Vec<StorageConfig>,
    pub(crate) remote_storage: Option<StorageConfig>,
    /// Endpoint answering JSON with the caller's `ip`, `country`, `timezone` and `loc`: a proxy
    /// check's small reply through each exit. Required.
    pub(crate) proxy_check_url: String,
    /// Endpoint answering a fixed body of exactly 262144 bytes, not cached: its download's time
    /// through an exit is the exit's speed (2026-12-08). Required.
    pub(crate) proxy_speed_url: String,
    /// The proxy seed file.
    pub(crate) proxies_file: PathBuf,
    /// Each kind of seed data's sets ([`crate::services::seeds`]), in their order.
    pub(crate) seeds: BTreeMap<String, Vec<SetDir>>,
    /// How long a finished task is kept (`results.keep_days`).
    pub(crate) keep_results: Duration,
    /// The block lists' addresses (https), in the order written.
    pub(crate) block_lists: Arc<[String]>,
    /// The notice lists' addresses (https), in the order written.
    pub(crate) notice_lists: Arc<[String]>,
}

/// The `worker` section as written in the file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerSection {
    #[serde(default = "default_addr")]
    addr: SocketAddr,
    /// What a proxy check asks and what it downloads: required, named in the file alone, as the
    /// filter lists are (a service's name is no code's; `config.example.yaml`).
    proxy_check_url: String,
    proxy_speed_url: String,
    #[serde(default = "default_proxies_file")]
    proxies_file: PathBuf,
    #[serde(default)]
    seeds: BTreeMap<String, Vec<SetDir>>,
    /// The block and notice lists: required, named in the file alone, each with why it is there
    /// (`config.example.yaml`).
    block_lists: Vec<String>,
    notice_lists: Vec<String>,
    #[serde(rename = "stores")]
    storages: storage::Storages,
}

fn default_addr() -> SocketAddr {
    SocketAddr::from(([0, 0, 0, 0], 8092))
}
fn default_proxies_file() -> PathBuf {
    PathBuf::from("./seed/proxies.yaml")
}

impl Section for WorkerSection {
    const NAME: &'static str = "worker";
}

impl Config {
    /// The configuration in `file`, with what is sized from `machine`.
    ///
    /// # Errors
    /// `ConfigError`, naming the file, when the `worker` section is absent or does not read (its
    /// block and notice lists, `proxy_check_url` and `proxy_speed_url` are required), it lists no
    /// local store, a kind of seed data or one of its sets has a name that is not valid, a kind of
    /// seed data is a fetched kind ([`fetched::KINDS`]), a kind lists no set or one set twice, a
    /// block or notice list's address is no https address or is written twice, the `results`
    /// section does not read or keeps results for 0 days, `postgres_url` is not set, or the
    /// machine's memory cannot be read.
    pub fn load(file: &ConfigFile, infra: InfraConfig, machine: &Machine) -> anyhow::Result<Self> {
        let s: WorkerSection = file.required_section()?;
        if s.storages.local.is_empty() {
            return Err(file
                .invalid("worker.stores.local must list at least one store")
                .into());
        }
        for (kind, sets) in &s.seeds {
            let problem = if !is_valid_name(kind) {
                Some("a kind's name is 1-64 of a-z, 0-9, '-', '_'".into())
            } else if fetched::is_fetched(kind) {
                Some(
                    "a fetched kind is downloaded from the addresses worker.block_lists and \
                     worker.notice_lists name, never loaded from directories"
                        .into(),
                )
            } else {
                check_sets(sets).err()
            };
            if let Some(problem) = problem {
                return Err(file
                    .invalid(format!("worker.seeds.{kind}: {problem}"))
                    .into());
            }
        }
        for (key, lists) in [
            ("block_lists", &s.block_lists),
            ("notice_lists", &s.notice_lists),
        ] {
            if let Some(problem) = check_lists(lists) {
                return Err(file.invalid(format!("worker.{key}{problem}")).into());
            }
        }
        let results = ResultsSection::load(file)?;
        Ok(Self {
            postgres_url: file.required(infra.postgres_url.clone(), "postgres_url")?,
            infra,
            addr: s.addr,
            pg_connections: machine::pg_connections(machine),
            seed_listings: machine::seed_listings(machine),
            at_once: machine::at_once(machine)?,
            local_storages: s.storages.local,
            remote_storage: s.storages.remote,
            proxy_check_url: s.proxy_check_url,
            proxy_speed_url: s.proxy_speed_url,
            proxies_file: s.proxies_file,
            seeds: s.seeds,
            keep_results: Duration::from_millis(results.keep_ms()),
            block_lists: s.block_lists.into(),
            notice_lists: s.notice_lists.into(),
        })
    }
}

/// What is wrong with the filter lists' addresses `lists`, if anything.
fn check_lists(lists: &[String]) -> Option<String> {
    lists.iter().enumerate().find_map(|(n, list)| {
        if !Url::parse(list).is_ok_and(|address| address.scheme() == "https") {
            Some(format!("[{n}]: {list:?} is no https address"))
        } else if lists[..n].contains(list) {
            Some(format!("[{n}]: {list:?} is written twice"))
        } else {
            None
        }
    })
}

#[cfg(test)]
#[path = "../../tests/unit/config/mod.rs"]
mod tests;
