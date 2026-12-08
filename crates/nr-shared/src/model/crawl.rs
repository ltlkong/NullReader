//! What a task is: a scrape, or a crawl, a map, a search or a batch, a parent that makes a scrape
//! task (a child) of each page it asks for ([`TaskTypeSpec`]).

use serde::{Deserialize, Serialize};

use super::{Artifact, Ended, Failure, NotMade, ScraperKind, TaskEnd, TaskId, TaskResult};

/// What a task is, with the fields its own request gave ([`super::TaskSpec::type_spec`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TaskTypeSpec {
    /// One page (`POST /v1/scrape`), or a page of a crawl, a map, a search or a batch (a child:
    /// [`super::TaskSpec::parent`]).
    Scrape,
    /// A page and the pages of its site found from it (`POST /v1/crawl`).
    Crawl(CrawlSpec),
    /// A site's addresses, no page of them collected (`POST /v1/map`): a parent, as a crawl is.
    Map(MapSpec),
    /// A search engine's results for a query (`POST /v1/search`).
    Search(SearchSpec),
    /// The pages of the addresses its request lists (`POST /v1/batch/scrape`).
    Batch(BatchSpec),
    /// An uploaded file, parsed (`POST /v1/parse`): no address, no route, its parses set as it is
    /// made.
    Parse(UploadSpec),
}

impl TaskTypeSpec {
    /// Its type, as a task's row says it (`task_type`).
    pub fn task_type(&self) -> TaskType {
        match self {
            TaskTypeSpec::Scrape => TaskType::Scrape,
            TaskTypeSpec::Crawl(_) => TaskType::Crawl,
            TaskTypeSpec::Map(_) => TaskType::Map,
            TaskTypeSpec::Search(_) => TaskType::Search,
            TaskTypeSpec::Batch(_) => TaskType::Batch,
            TaskTypeSpec::Parse(_) => TaskType::Parse,
        }
    }
}

/// A task's type: what its row says it is (`task_type`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, strum::IntoStaticStr)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
#[strum(serialize_all = "snake_case")]
pub enum TaskType {
    /// A scrape.
    Scrape,
    /// A crawl.
    Crawl,
    /// A map.
    Map,
    /// A search.
    Search,
    /// A batch scrape.
    Batch,
    /// The parse of an uploaded file.
    Parse,
}

impl TaskType {
    /// The name as written (`crawl`).
    pub fn as_str(self) -> &'static str {
        self.into()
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

/// A batch scrape's own fields, as accepted ([`TaskTypeSpec::Batch`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BatchSpec {
    /// The addresses, in the request's order: a child of each.
    pub urls: Vec<BatchUrl>,
}

/// An address of a batch, as the request sent it and as the planner cleaned it when it took the
/// request, once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct BatchUrl {
    /// As the request sent it: its child's original address.
    pub sent: String,
    /// As the planner cleaned it: where its child is asked.
    pub url: String,
    /// Its origin (`scheme://host[:port]`), as the cleaning gave it: its child's site.
    pub origin: String,
}

/// An uploaded file a parse task parses ([`TaskTypeSpec::Parse`]), as the planner stored it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct UploadSpec {
    /// Its file's name, as its part named it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The kind of file it is (`nr_shared::content`): by the type its part named, else its name's
    /// extension, else its bytes.
    #[cfg_attr(feature = "openapi", schema(value_type = String))]
    pub kind: super::ContentKind,
    /// The type it is stored with: the one its part named, else the one its name or its bytes
    /// showed.
    pub content_type: String,
    /// The charset its part's type named.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charset: Option<String>,
    /// Its size in bytes.
    pub size: u64,
    /// The key it is stored under, by which its parses read it.
    pub storage_key: String,
}

/// What a parent reads of a child that ended: of a scrape's answer, what a batch lists of it.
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
    /// The scraper kind of the step that produced its artifacts; none unless it succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scraper: Option<ScraperKind>,
    /// From its creation until it ended.
    #[serde(default)]
    pub total_ms: u64,
    /// The formats asked for that its page could not be made into, each with why.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub not_made: Vec<NotMade>,
    /// Why it ended failed; none when it succeeded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<TaskEnd>,
}

impl ChildEnd {
    /// The child's result, as its own answer holds it; none for a failed child that holds no
    /// failure or no why it ended.
    pub fn result(&self) -> Option<TaskResult> {
        Some(match self.status {
            Ended::Success => TaskResult::Success {
                task_id: self.task_id,
                total_ms: self.total_ms,
                artifacts: self.artifacts.clone(),
                scraper: self.scraper.clone(),
                pages: Vec::new(),
                not_made: self.not_made.clone(),
                results: Vec::new(),
                // A child takes no stored page.
                served_from: None,
            },
            Ended::Failed => TaskResult::Failed {
                task_id: self.task_id,
                total_ms: self.total_ms,
                cause: self.error.clone()?,
                ended: self.ended.clone()?,
                results: Vec::new(),
            },
        })
    }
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

/// An address of a batch, as its result holds it ([`super::TaskResult`]'s `results`, in the
/// request's order).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchPage {
    /// The address's task (the batch's child).
    pub task_id: TaskId,
    /// What the child ended with; none for a child still open when the batch ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<TaskResult>,
}
