//! What a task is: a scrape, or a crawl, a map or a search, a parent that makes a scrape task (a
//! child) of each page it asks for ([`TaskTypeSpec`]).

use serde::{Deserialize, Serialize};

use super::{Artifact, Ended, Failure, TaskId};

/// What a task is, with the fields its own request gave ([`super::TaskSpec::type_spec`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskTypeSpec {
    /// One page (`POST /v1/scrape`), or a page of a crawl, a map or a search (a child:
    /// [`super::TaskSpec::parent`]).
    Scrape,
    /// A page and the pages of its site found from it (`POST /v1/crawl`).
    Crawl(CrawlSpec),
    /// A site's addresses, no page of them collected (`POST /v1/map`): a parent, as a crawl is.
    Map(MapSpec),
    /// A search engine's results for a query (`POST /v1/search`).
    Search(SearchSpec),
}

impl TaskTypeSpec {
    /// Its type, as a task's row says it (`task_type`).
    pub fn task_type(&self) -> TaskType {
        match self {
            TaskTypeSpec::Scrape => TaskType::Scrape,
            TaskTypeSpec::Crawl(_) => TaskType::Crawl,
            TaskTypeSpec::Map(_) => TaskType::Map,
            TaskTypeSpec::Search(_) => TaskType::Search,
        }
    }
}

/// A task's type: what its row says it is (`task_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum TaskType {
    /// A scrape.
    Scrape,
    /// A crawl.
    Crawl,
    /// A map.
    Map,
    /// A search.
    Search,
}

impl TaskType {
    /// The name as written (`crawl`).
    pub fn as_str(self) -> &'static str {
        match self {
            TaskType::Scrape => "scrape",
            TaskType::Crawl => "crawl",
            TaskType::Map => "map",
            TaskType::Search => "search",
        }
    }
}

/// How far into its site a crawl or a map reaches, as its request named it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct Reach {
    /// The scope: that address and those below it by whole path segments, as the planner cleaned
    /// it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    /// The hosts below the one the start page replied at are in the scope too.
    pub include_subdomains: bool,
    /// How the site's sitemaps are read.
    pub sitemap: SitemapUse,
}

/// How a crawl or a map reads its site's sitemaps (`sitemap`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum SitemapUse {
    /// The sitemaps' addresses beside the pages' links.
    #[default]
    Include,
    /// The sitemaps' addresses alone: no link followed.
    Only,
    /// No sitemap read.
    Skip,
}

/// A crawl's own fields, as accepted ([`TaskTypeSpec::Crawl`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct CrawlSpec {
    /// The pages collected at most.
    pub limit: u32,
    /// How many links from its start are followed, 0 being the start page alone.
    pub max_depth: u32,
    /// With any, only an address one of them matches (its path and query) is followed.
    pub include: Vec<String>,
    /// An address one of them matches is never followed: regular expressions, as given.
    pub exclude: Vec<String>,
    /// How far into its site it reaches.
    pub reach: Reach,
    /// It reads no rule of the site's robots.txt; false: it keeps to them.
    pub ignore_robots: bool,
}

/// A map's own fields, as accepted ([`TaskTypeSpec::Map`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct MapSpec {
    /// The addresses listed at most.
    pub limit: u32,
    /// Only the addresses that hold it, in the address or in the link's words, case ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    /// How far into its site it reaches.
    pub reach: Reach,
}

/// A search's own fields, as accepted ([`TaskTypeSpec::Search`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct SearchSpec {
    /// What is searched for, trimmed.
    pub query: String,
    /// The search engine whose result pages are read, or the third-party search API that answers
    /// it, by its name.
    pub engine: String,
    /// The results listed at most.
    pub limit: u32,
}

/// What a crawl, a map or a search reads of a child that ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChildEnd {
    /// The child's id.
    pub task_id: TaskId,
    /// Its address as asked (its `url`).
    pub url: String,
    /// The address it replied at (its winning step's, after redirects); none for a child no step
    /// won.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replied_url: Option<String>,
    /// How it ended.
    pub status: Ended,
    /// Its artifacts, by format, as its row holds them; empty unless it succeeded.
    #[serde(default)]
    pub artifacts: Vec<Artifact>,
    /// Why it failed; none when it succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<Failure>,
    /// The bytes its steps sent and received through the exits, added to its parent's.
    pub traffic_bytes: u64,
}

/// A page a crawl collected, as its result holds it ([`super::TaskResult::pages`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrawlPage {
    /// The page's task (the crawl's child).
    pub task_id: TaskId,
    /// Its address as asked.
    pub url: String,
    /// The address it replied at.
    pub replied_url: String,
    /// Its artifacts of the request's formats.
    pub artifacts: Vec<Artifact>,
}
