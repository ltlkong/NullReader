//! A crawl's, a map's, a search's or a batch's request (a parent's) checked as a scrape's is, by
//! what needs no I/O.

use nr_shared::api::{BatchScrapeRequest, CrawlRequest, MapRequest, Refused, SearchRequest};
use nr_shared::error::chain;
use nr_shared::model::{
    BatchSpec, BatchUrl, CrawlSpec, Format, MapSpec, Reach, SearchSpec, Selectors, TaskTypeSpec,
    Verb,
};
use nr_shared::registry::{Ladder, Snapshot};
use nr_shared::site::{NormalizedUrl, UrlCleaner};
use url::Url;

use super::capabilities;
use crate::helpers::validation::{self, Limits, ValidRequest};
use crate::services::addresses;
use crate::services::planning::FileKind;
use crate::services::search::apis::SearchApis;
use crate::services::search::{self, engines};
use crate::services::site_walk;
use crate::services::site_walk::crawl::Patterns;
use crate::services::site_walk::scope::problem as scope_problem;
use nr_shared::http::ApiError;

/// What a parent's request is checked by.
pub(crate) struct Checking<'a> {
    pub limits: &'a Limits,
    pub allow_private: bool,
    pub cleaner: &'a dyn UrlCleaner,
    pub links: &'a Format,
    pub sitemap: &'a Format,
    pub selected: &'a Format,
    pub apis: &'a SearchApis,
}

/// A parent's request that passed its checks, and what its children are asked for.
#[derive(Debug)]
pub(crate) struct Parent {
    /// The request as its task is made of.
    pub request: ValidRequest,
    /// The formats a page is asked for.
    pages: Vec<Format>,
    /// The format a sitemap file (or a robots.txt) is asked for, when it reads them.
    files: Option<Format>,
}

impl Parent {
    /// Fails unless the scrapers running now (`snapshot`) serve its pages' formats and the verbs
    /// of their actions, all by one kind, and its sitemap files' format, each by the kinds its
    /// children are planned by ([`FileKind::rungs`]: `ladder`, or the file kind for a file).
    pub(crate) fn served(
        &self,
        snapshot: &Snapshot,
        files_kind: &FileKind,
        ladder: &Ladder,
    ) -> Result<(), ApiError> {
        if !self.pages.is_empty() {
            let rungs = files_kind.rungs(true, &self.pages, ladder);
            let verbs = Verb::of(&self.request.actions);
            capabilities::check(snapshot, rungs, &self.pages, &verbs)?;
        }
        if let Some(files) = &self.files {
            let files = std::slice::from_ref(files);
            capabilities::check(snapshot, files_kind.rungs(true, files, ladder), files, &[])?;
        }
        Ok(())
    }
}

/// A crawl's request, checked.
pub(crate) fn crawl(req: CrawlRequest, checking: &Checking<'_>) -> Result<Parent, ApiError> {
    req.check().map_err(refused)?;
    let url = validation::address(&req.url, checking.allow_private, checking.cleaner)?;
    let (start, under) = reach(&url.url, req.under.as_deref(), checking)?;
    Patterns::compile(&req.include, &req.exclude)
        .map_err(|err| ApiError::bad_request("invalid_patterns", chain(&err).to_string()))?;
    let formats = validation::formats(req.formats, checking.limits)?;
    let country = validation::country(req.country)?;
    let kind = TaskTypeSpec::Crawl(CrawlSpec {
        limit: req.limit,
        max_depth: req.max_depth,
        include: req.include,
        exclude: req.exclude,
        reach: Reach {
            under: under.as_ref().map(ToString::to_string),
            include_subdomains: req.include_subdomains,
            sitemap: req.sitemap,
        },
        ignore_robots: req.ignore_robots,
    });
    let reads = site_walk::reads(&kind, &start, under.as_ref());
    let mut pages = formats.clone();
    if reads.links && !pages.contains(checking.links) {
        pages.push(checking.links.clone());
    }
    Ok(Parent {
        files: reads.files.then(|| checking.sitemap.clone()),
        pages,
        request: ValidRequest {
            type_spec: kind,
            url,
            original_url: req.url,
            formats,
            sync: req.sync,
            country,
            actions: Vec::new(),
            selectors: Selectors::new(),
            timeout_ms: req.timeout_ms,
            max_age_ms: None,
        },
    })
}

/// A map's request, checked: it takes no formats, its `search` trimmed.
pub(crate) fn map(req: MapRequest, checking: &Checking<'_>) -> Result<Parent, ApiError> {
    req.check().map_err(refused)?;
    let url = validation::address(&req.url, checking.allow_private, checking.cleaner)?;
    let (start, under) = reach(&url.url, req.under.as_deref(), checking)?;
    let country = validation::country(req.country)?;
    let kind = TaskTypeSpec::Map(MapSpec {
        limit: req.limit,
        search: req.search.map(|search| search.trim().to_owned()),
        reach: Reach {
            under: under.as_ref().map(ToString::to_string),
            include_subdomains: req.include_subdomains,
            sitemap: req.sitemap,
        },
    });
    let reads = site_walk::reads(&kind, &start, under.as_ref());
    Ok(Parent {
        files: reads.files.then(|| checking.sitemap.clone()),
        pages: if reads.links {
            vec![checking.links.clone()]
        } else {
            Vec::new()
        },
        request: ValidRequest {
            type_spec: kind,
            url,
            original_url: req.url,
            formats: Vec::new(),
            sync: req.sync,
            country,
            actions: Vec::new(),
            selectors: Selectors::new(),
            timeout_ms: req.timeout_ms,
            max_age_ms: None,
        },
    })
}

/// A search's request, checked.
pub(crate) fn search(req: SearchRequest, checking: &Checking<'_>) -> Result<Parent, ApiError> {
    req.check().map_err(refused)?;
    let query = req.query.trim().to_owned();
    let engine = req.engine.unwrap_or_else(|| engines::DEFAULT.to_owned());
    let (url, pages) = match engines::named(&engine) {
        Some(native) => {
            let first = native.first_url(&query);
            let url = validation::address(&first, checking.allow_private, checking.cleaner)?;
            (url, vec![checking.selected.clone()])
        }
        None if checking.apis.get(&engine).is_some() => (no_address(), Vec::new()),
        None => {
            return Err(ApiError::bad_request(
                "invalid_engine",
                format!(
                    "engine {engine} is none this deployment knows ({})",
                    search::known(checking.apis)
                ),
            ));
        }
    };
    let country = validation::country(req.country)?;
    Ok(Parent {
        files: None,
        pages,
        request: ValidRequest {
            type_spec: TaskTypeSpec::Search(SearchSpec {
                query,
                engine,
                limit: req.limit,
            }),
            original_url: url.url.clone(),
            url,
            formats: Vec::new(),
            sync: req.sync,
            country,
            actions: Vec::new(),
            selectors: Selectors::new(),
            timeout_ms: None,
            max_age_ms: None,
        },
    })
}

/// A batch scrape's request, checked: every address cleaned once, kept beside the one sent, each
/// bad one named in one refusal (`invalid_urls`: its place in `urls`, the address, why), then what
/// each page is asked for, as a scrape's request is checked. Its task is made of its first address.
pub(crate) fn batch(req: BatchScrapeRequest, checking: &Checking<'_>) -> Result<Parent, ApiError> {
    req.check().map_err(refused)?;
    let mut first = None;
    let mut urls = Vec::with_capacity(req.urls.len());
    let mut bad = Vec::new();
    for (index, raw) in req.urls.into_iter().enumerate() {
        match validation::address(&raw, checking.allow_private, checking.cleaner) {
            Ok(url) => {
                urls.push(BatchUrl {
                    url: url.url.clone(),
                    origin: url.origin.clone(),
                    sent: raw,
                });
                if index == 0 {
                    first = Some(url);
                }
            }
            Err(err) => bad.push(format!("urls[{index}] ({raw}): {}", err.message)),
        }
    }
    let url = match first {
        Some(url) if bad.is_empty() => url,
        _ => return Err(ApiError::bad_request("invalid_urls", bad.join("; "))),
    };
    let formats = validation::page(req.formats, &req.actions, &req.selectors, checking.limits)?;
    let country = validation::country(req.country)?;
    let original_url = urls[0].sent.clone();
    Ok(Parent {
        files: None,
        pages: formats.clone(),
        request: ValidRequest {
            type_spec: TaskTypeSpec::Batch(BatchSpec { urls }),
            url,
            original_url,
            formats,
            sync: req.sync,
            country,
            actions: req.actions,
            selectors: req.selectors,
            timeout_ms: req.timeout_ms,
            max_age_ms: None,
        },
    })
}

/// The address of a task that fetches none of its own (a search a third party's API answers):
/// empty.
fn no_address() -> NormalizedUrl {
    NormalizedUrl {
        url: String::new(),
        origin: String::new(),
        host: String::new(),
        path: String::new(),
        query_keys: Vec::new(),
        identity: String::new(),
    }
}

/// The start address `start` (cleaned) and the request's `under`, cleaned as the start is.
fn reach(
    start: &str,
    under: Option<&str>,
    checking: &Checking<'_>,
) -> Result<(Url, Option<Url>), ApiError> {
    let start = Url::parse(start).map_err(unparsed)?;
    let Some(under) = under else {
        return Ok((start, None));
    };
    let under = addresses::write(under, checking.allow_private, checking.cleaner)
        .map_err(|err| ApiError::bad_request("invalid_under", format!("under: {}", chain(&err))))?;
    let under = Url::parse(&under.url).map_err(unparsed)?;
    match scope_problem(&start, &under) {
        Some(problem) => Err(ApiError::bad_request("invalid_under", problem)),
        None => Ok((start, Some(under))),
    }
}

/// A cleaned address that does not parse.
fn unparsed(err: url::ParseError) -> ApiError {
    tracing::error!(error = %chain(&err), "a cleaned address does not parse");
    ApiError::internal("a cleaned address does not parse")
}

/// A request refused by its fields alone.
fn refused(refused: Refused) -> ApiError {
    ApiError::bad_request(refused.code(), refused.to_string())
}

#[cfg(test)]
#[path = "../../../tests/unit/services/requests/parents.rs"]
mod tests;
