//! Planner configuration: the `planner` section of the config file, and the `proxies` section.

pub(crate) mod machine;

use std::net::SocketAddr;

use nr_shared::api::LONGEST_DEADLINE_MS;
use nr_shared::config::{ConfigFile, InfraConfig, ResultsSection, Section, instance_id};
use nr_shared::machine::{Capacity, Machine, Share};
use nr_shared::model::{Country, Format, ScraperKind, TaskType};
use nr_shared::proxy_pool::choice::ChoiceConfig;
use nr_shared::registry::Ladder;
use serde::Deserialize;

use self::machine::Holdings;
use crate::helpers::validation::Limits;

/// The least time a deployment may give a type of task (`planner.deadline_ms`).
pub(crate) const DEADLINE_LEAST_MS: u64 = 1_000;

/// The planner's configuration, loaded from the config file.
#[derive(Debug, Clone)]
pub struct Config {
    /// The top-level keys every service shares: where Valkey and Postgres are, and how logs are
    /// written.
    pub infra: InfraConfig,
    /// The Postgres address (`postgres_url`, which the planner requires).
    pub postgres_url: String,
    /// This process's identity, `planner-<uuid>`, new on every start.
    pub instance: String,
    /// The address its HTTP API listens on (`planner.addr`).
    pub addr: SocketAddr,
    /// SSRF guard: private/loopback targets are refused unless explicitly allowed.
    pub allow_private_hosts: bool,
    /// Bounds on what a request may ask, the time each type of task is given
    /// (`planner.deadline_ms`), the formats of a request that names none, and how old a stored page
    /// a scrape takes (`results.keep_days`, `planner.default_max_age_ms`).
    pub limits: Limits,
    /// The country of a request that names none and whose URL shows no country whose market an exit
    /// serves.
    pub default_country: Country,
    /// The share of the memory it has that its holdings are given (`machine`).
    pub memory_share: Share,
    /// The bytes each of its holdings is given ([`Holdings::of`]).
    pub(crate) held: Holdings,
    /// Its Postgres pool's connections ([`machine::pg_connections`]).
    pub(crate) pg_connections: u32,
    /// The tasks it plans or ends at once ([`machine::tasks`]).
    pub(crate) tasks: Capacity,
    /// The `proxies` section: how exits are chosen.
    pub proxies: ChoiceConfig,
    /// The kinds that serve user requests, in one order across classes, the lightest first
    /// (`ladder`).
    pub ladder: Ladder,
    /// The formats the parent tasks read their children by (`planner.formats`).
    pub formats: FormatsConfig,
    /// The one kind a crawl's or a map's robots.txt and sitemap files go to, not by the ladder
    /// (`planner.files_kind`).
    pub files_kind: ScraperKind,
}

/// The `planner.formats` section.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormatsConfig {
    /// The format a crawl's or a map's page's links are read by.
    pub links: Format,
    /// The format a robots.txt's or a sitemap file's addresses are read by.
    pub sitemap: Format,
    /// The format a search's result page is asked for, with its engine's selectors, and read by.
    pub selected: Format,
}

/// The `planner.deadline_ms` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Deadlines {
    /// A scrape's (`scrape`).
    pub scrape: u64,
    /// A crawl's (`crawl`).
    pub crawl: u64,
    /// A map's (`map`).
    pub map: u64,
    /// A search's (`search`).
    pub search: u64,
    /// A batch scrape's (`batch`).
    pub batch: u64,
    /// An uploaded file's parse's (`parse`).
    pub parse: u64,
}

impl Default for Deadlines {
    fn default() -> Self {
        Self {
            scrape: 30_000,
            crawl: 1_800_000,
            map: 1_800_000,
            search: 120_000,
            batch: 1_800_000,
            parse: 120_000,
        }
    }
}

impl Deadlines {
    /// The time a task of `task_type` is given.
    pub fn of(&self, task_type: TaskType) -> u64 {
        match task_type {
            TaskType::Scrape => self.scrape,
            TaskType::Crawl => self.crawl,
            TaskType::Map => self.map,
            TaskType::Search => self.search,
            TaskType::Batch => self.batch,
            TaskType::Parse => self.parse,
        }
    }

    /// The first type whose time is out of its bounds: its key and the time it was given.
    fn out_of_bounds(&self) -> Option<(&'static str, u64)> {
        [
            ("scrape", self.scrape),
            ("crawl", self.crawl),
            ("map", self.map),
            ("search", self.search),
            ("batch", self.batch),
            ("parse", self.parse),
        ]
        .into_iter()
        .find(|(_, ms)| !(DEADLINE_LEAST_MS..=LONGEST_DEADLINE_MS).contains(ms))
    }
}

/// The `planner` section as written in the file.
#[derive(Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct PlannerSection {
    addr: SocketAddr,
    allow_private_hosts: bool,
    deadline_ms: Deadlines,
    default_formats: Vec<Format>,
    default_max_age_ms: u64,
    default_country: String,
    memory_share: Share,
    ladder: Ladder,
    formats: Option<FormatsConfig>,
    files_kind: Option<ScraperKind>,
}

impl Default for PlannerSection {
    fn default() -> Self {
        let limits = Limits::default();
        Self {
            addr: SocketAddr::from(([0, 0, 0, 0], 8090)),
            allow_private_hosts: false,
            deadline_ms: limits.deadlines,
            default_formats: limits.default_formats,
            default_max_age_ms: limits.default_max_age_ms,
            default_country: "US".to_string(),
            memory_share: machine::SHARE,
            ladder: Ladder::default(),
            formats: None,
            files_kind: None,
        }
    }
}

impl Section for PlannerSection {
    const NAME: &'static str = "planner";
}

impl Config {
    /// The configuration in `file`, sized from `machine`; read once at start.
    ///
    /// # Errors
    /// `ConfigError`, naming the file, when a section does not read or a value is out of range or
    /// missing, or the machine's memory cannot be read.
    pub fn load(file: &ConfigFile, infra: InfraConfig, machine: &Machine) -> anyhow::Result<Self> {
        let s: PlannerSection = file.section()?;
        if let Some((key, ms)) = s.deadline_ms.out_of_bounds() {
            return Err(file
                .invalid(format!(
                    "planner.deadline_ms.{key} must be between {DEADLINE_LEAST_MS} and \
                     {LONGEST_DEADLINE_MS} (got {ms})"
                ))
                .into());
        }
        // The oldest stored page a scrape may take is bounded by how long its files are kept.
        let results = ResultsSection::load(file)?;
        if s.default_max_age_ms > results.keep_ms() {
            return Err(file
                .invalid(format!(
                    "planner.default_max_age_ms must be from 0 to results.keep_days in ms, {} \
                     (got {})",
                    results.keep_ms(),
                    s.default_max_age_ms
                ))
                .into());
        }
        let Ok(default_country) = Country::parse(&s.default_country) else {
            return Err(file
                .invalid("planner.default_country must be an ISO 3166-1 alpha-2 code")
                .into());
        };
        let Some(formats) = s.formats else {
            return Err(file
                .invalid(
                    "planner.formats is required: its links, sitemap and selected name the formats \
                     a crawl, a map or a search reads its children by",
                )
                .into());
        };
        let Some(files_kind) = s.files_kind else {
            return Err(file
                .invalid(
                    "planner.files_kind is required: it names the kind a crawl's or a map's \
                     robots.txt and sitemap files go to",
                )
                .into());
        };
        Ok(Self {
            postgres_url: file.required(infra.postgres_url.clone(), "postgres_url")?,
            infra,
            instance: instance_id("planner"),
            addr: s.addr,
            allow_private_hosts: s.allow_private_hosts,
            limits: Limits {
                deadlines: s.deadline_ms,
                default_formats: s.default_formats,
                max_age_most_ms: results.keep_ms(),
                default_max_age_ms: s.default_max_age_ms,
            },
            default_country,
            memory_share: s.memory_share,
            held: Holdings::of(machine, s.memory_share.get()),
            pg_connections: machine::pg_connections(machine),
            tasks: machine::tasks(machine)?,
            proxies: file.section()?,
            ladder: s.ladder,
            formats,
            files_kind,
        })
    }
}

#[cfg(test)]
#[path = "../../tests/unit/config/mod.rs"]
mod tests;
