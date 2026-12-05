//! What the search module's tests, the intake's and the requests' share.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use nr_shared::model::{CountryChoice, Format, SearchSpec, TaskId, TaskSpec, TaskTypeSpec};
use nr_shared::time::Clock;
use nr_testing::site::PassThrough;
use serde_json::json;

use crate::services::child_files::sample::MemoryFiles;
use crate::services::parent::sample::{BUDGET, SCRAPE_MS, T0};
use crate::services::parent::traffic_limit;
use crate::services::search::SearchService;
use crate::services::search::apis::{Hit, SearchApi, SearchApiError, SearchApis};

/// The format the search module's tests ask and read a result page by.
pub(crate) const VALUES: Format = Format::from_static("page-values");

/// [`VALUES`] held for as long as the tests run, for what is given it by reference.
pub(crate) static VALUES_HELD: Format = VALUES;

/// The search module over `files`, with no search API.
pub(crate) fn search_service(files: Arc<MemoryFiles>) -> SearchService {
    with_apis(files, SearchApis::default())
}

/// The search module over `files`, with the search APIs `apis`.
pub(crate) fn with_apis(files: Arc<MemoryFiles>, apis: SearchApis) -> SearchService {
    SearchService::new(
        files,
        Arc::new(PassThrough),
        false,
        VALUES,
        apis,
        SCRAPE_MS,
        Clock::simulated(T0),
    )
}

/// A search API that answers what it was given, or fails, and keeps what it was asked.
pub(crate) struct StubApi {
    pub answer: Result<Vec<Hit>, String>,
    pub asked: Mutex<Vec<(String, String, u32)>>,
}

impl StubApi {
    /// One answering `hits`.
    pub(crate) fn answering(hits: Vec<Hit>) -> Arc<Self> {
        Arc::new(Self {
            answer: Ok(hits),
            asked: Mutex::new(Vec::new()),
        })
    }

    /// One failing, saying `why`.
    pub(crate) fn failing(why: &str) -> Arc<Self> {
        Arc::new(Self {
            answer: Err(why.to_owned()),
            asked: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait]
impl SearchApi for StubApi {
    fn name(&self) -> &'static str {
        "stub"
    }

    async fn search(
        &self,
        query: &str,
        country: &str,
        limit: u32,
    ) -> Result<Vec<Hit>, SearchApiError> {
        self.asked
            .lock()
            .unwrap()
            .push((query.to_owned(), country.to_owned(), limit));
        self.answer
            .clone()
            .map_err(|why| SearchApiError::new(why, None))
    }
}

/// A result: its address, title and snippet.
pub(crate) fn hit(url: &str, title: &str, snippet: &str) -> Hit {
    Hit {
        url: url.to_owned(),
        title: title.to_owned(),
        snippet: snippet.to_owned(),
    }
}

/// A search of `query` on `engine`, listing at most `limit` results.
pub(crate) fn search_of(query: &str, engine: &str, limit: u32) -> SearchSpec {
    SearchSpec {
        query: query.to_owned(),
        engine: engine.to_owned(),
        limit,
    }
}

/// The search `id` of `request` whose first result page is at `url` (empty for a search API's),
/// made at [`T0`] with [`BUDGET`].
pub(crate) fn search_task(id: TaskId, url: &str, request: SearchSpec) -> TaskSpec {
    let kind = TaskTypeSpec::Search(request);
    let origin = url::Url::parse(url)
        .map_or_else(|_| String::new(), |url| url.origin().ascii_serialization());
    TaskSpec {
        id,
        traffic_limit_bytes: traffic_limit(&kind),
        type_spec: kind,
        parent: None,
        url: url.to_owned(),
        original_url: url.to_owned(),
        origin,
        formats: Vec::new(),
        country: "US".to_owned(),
        country_chosen: CountryChoice::Default,
        actions: Vec::new(),
        selectors: BTreeMap::new(),
        deadline_at_ms: T0 + BUDGET,
        created_at_ms: T0,
        reply_to: None,
    }
}

/// The values file of a result page whose places from 1 hold `results`, every other place of a page
/// of `size` reading an empty string.
pub(crate) fn values_body(results: &[(&str, &str, &str)], size: u32) -> Vec<u8> {
    let mut values = serde_json::Map::new();
    for i in 1..=size {
        let (url, title, snippet) = results.get(i as usize - 1).copied().unwrap_or_default();
        values.insert(format!("url_{i}"), json!(url));
        values.insert(format!("title_{i}"), json!(title));
        values.insert(format!("snippet_{i}"), json!(snippet));
    }
    serde_json::to_vec(&json!({"values": values, "refound": {}, "failed": {}})).unwrap()
}
