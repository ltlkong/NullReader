//! Worker configuration: the `worker` section of the config file, and what is sized from the
//! machine ([`machine`]).

pub(crate) mod machine;
mod storage;

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use nr_shared::config::{ConfigFile, InfraConfig, Section};
use nr_shared::machine::Machine;
use nr_shared::seed::{SetDir, check_sets, is_valid_name};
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
    pub(crate) local_storages: Vec<StorageConfig>,
    pub(crate) remote_storage: Option<StorageConfig>,
    /// Endpoint returning JSON with `ip` and `country` of the caller.
    pub(crate) proxy_check_url: String,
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

/// The `results` section: how long finished tasks are kept.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ResultsSection {
    keep_days: u32,
}

impl Default for ResultsSection {
    fn default() -> Self {
        Self { keep_days: 7 }
    }
}

impl Section for ResultsSection {
    const NAME: &'static str = "results";
}

/// The `worker` section as written in the file.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct WorkerSection {
    #[serde(default = "default_addr")]
    addr: SocketAddr,
    #[serde(default = "default_proxy_check_url")]
    proxy_check_url: String,
    #[serde(default = "default_proxies_file")]
    proxies_file: PathBuf,
    #[serde(default)]
    seeds: BTreeMap<String, Vec<SetDir>>,
    #[serde(default = "default_block_lists")]
    block_lists: Vec<String>,
    #[serde(default = "default_notice_lists")]
    notice_lists: Vec<String>,
    #[serde(rename = "stores")]
    storages: storage::Storages,
}

fn default_addr() -> SocketAddr {
    SocketAddr::from(([0, 0, 0, 0], 8092))
}
fn default_proxy_check_url() -> String {
    "https://ipinfo.io/json".into()
}
fn default_proxies_file() -> PathBuf {
    PathBuf::from("./seed/proxies.yaml")
}
/// The block lists: EasyList, EasyPrivacy and Peter Lowe's list, at the addresses
/// @ghostery/adblocker's own list sets read them from, and EasyList's chat widgets as uBlock Origin
/// publishes them.
fn default_block_lists() -> Vec<String> {
    [
        "https://raw.githubusercontent.com/ghostery/adblocker/master/packages/adblocker/assets/easylist/easylist.txt",
        "https://raw.githubusercontent.com/ghostery/adblocker/master/packages/adblocker/assets/easylist/easyprivacy.txt",
        "https://raw.githubusercontent.com/ghostery/adblocker/master/packages/adblocker/assets/peter-lowe/serverlist.txt",
        "https://ublockorigin.github.io/uAssets/thirdparties/easylist-chat.txt",
    ]
    .map(String::from)
    .to_vec()
}
/// EasyList's notice lists as published by uBlock Origin.
fn default_notice_lists() -> Vec<String> {
    [
        "https://ublockorigin.github.io/uAssets/thirdparties/easylist-cookies.txt",
        "https://ublockorigin.github.io/uAssets/thirdparties/easylist-newsletters.txt",
        "https://ublockorigin.github.io/uAssets/thirdparties/easylist-notifications.txt",
        "https://ublockorigin.github.io/uAssets/thirdparties/easylist-chat.txt",
    ]
    .map(String::from)
    .to_vec()
}

impl Section for WorkerSection {
    const NAME: &'static str = "worker";
}

impl Config {
    /// The configuration in `file`, with what is sized from `machine`.
    ///
    /// # Errors
    /// `ConfigError`, naming the file, when the `worker` section is absent or does not read, it
    /// lists no local store, a kind of seed data or one of its sets has a name that is not valid, a
    /// kind lists no set or one set twice, a block or notice list's address is no https address or
    /// is written twice, the `results` section does not read or keeps results for 0 days, or
    /// `postgres_url` is not set.
    pub fn load(file: &ConfigFile, infra: InfraConfig, machine: &Machine) -> anyhow::Result<Self> {
        let s: WorkerSection = file.required_section()?;
        if s.storages.local.is_empty() {
            return Err(file
                .invalid("worker.stores.local must list at least one store")
                .into());
        }
        for (kind, sets) in &s.seeds {
            let problem = if is_valid_name(kind) {
                check_sets(sets).err()
            } else {
                Some("a kind's name is 1-64 of a-z, 0-9, '-', '_'".into())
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
        let results: ResultsSection = file.section()?;
        if results.keep_days == 0 {
            return Err(file.invalid("results.keep_days must be at least 1").into());
        }
        Ok(Self {
            postgres_url: file.required(infra.postgres_url.clone(), "postgres_url")?,
            infra,
            addr: s.addr,
            pg_connections: machine::pg_connections(machine),
            seed_listings: machine::seed_listings(machine),
            local_storages: s.storages.local,
            remote_storage: s.storages.remote,
            proxy_check_url: s.proxy_check_url,
            proxies_file: s.proxies_file,
            seeds: s.seeds,
            keep_results: Duration::from_secs(u64::from(results.keep_days) * 24 * 3600),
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
