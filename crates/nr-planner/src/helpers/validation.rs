//! Request validation: everything that can be decided from the request alone, before any I/O.
//! Anything rejected here never costs a task.

use nr_shared::api::ScrapeRequest;
use nr_shared::model::{Action, Format, Selectors, TaskTypeSpec};
use nr_shared::site::{NormalizedUrl, UrlCleaner, UrlError, normalize};

use super::{actions, selectors};
use crate::config::Deadlines;
use nr_shared::http::ApiError;

/// Bounds applied to client-controlled values.
#[derive(Debug, Clone)]
pub struct Limits {
    /// The time each type of task is given (`planner.deadline_ms`).
    pub deadlines: Deadlines,
    /// The formats of a request that names none (`planner.default_formats`).
    pub default_formats: Vec<Format>,
    pub max_url_len: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            deadlines: Deadlines::default(),
            default_formats: Vec::new(),
            max_url_len: 8_192,
        }
    }
}

/// A request that passed validation, with values already normalized.
#[derive(Debug, Clone)]
pub(crate) struct ValidRequest {
    /// What the task is: a scrape, or a crawl or a map with its own fields.
    pub type_spec: TaskTypeSpec,
    pub url: NormalizedUrl,
    pub original_url: String,
    pub formats: Vec<Format>,
    pub sync: bool,
    pub country: Option<String>,
    pub actions: Vec<Action>,
    pub selectors: Selectors,
}

/// Validate and normalize (the URL cleaned by `cleaner`).
pub(crate) fn validate(
    req: ScrapeRequest,
    limits: &Limits,
    allow_private: bool,
    cleaner: &dyn UrlCleaner,
) -> Result<ValidRequest, ApiError> {
    let url = address(&req.url, limits, allow_private, cleaner)?;
    let formats = formats(req.formats, limits)?;
    actions::check(&req.actions, limits.deadlines.scrape)
        .map_err(|why| ApiError::bad_request("invalid_actions", why))?;
    selectors::check(&req.selectors, &req.actions)
        .map_err(|why| ApiError::bad_request("invalid_selectors", why))?;
    let country = country(req.country)?;
    Ok(ValidRequest {
        type_spec: TaskTypeSpec::Scrape,
        url,
        original_url: req.url,
        formats,
        sync: req.sync,
        country,
        actions: req.actions,
        selectors: req.selectors,
    })
}

/// A requested address, cleaned (by `cleaner`) and made canonical.
pub(crate) fn address(
    raw: &str,
    limits: &Limits,
    allow_private: bool,
    cleaner: &dyn UrlCleaner,
) -> Result<NormalizedUrl, ApiError> {
    if raw.len() > limits.max_url_len {
        return Err(ApiError::bad_request(
            "invalid_url",
            format!("url is longer than {} bytes", limits.max_url_len),
        ));
    }
    normalize(raw, allow_private, cleaner).map_err(url_error)
}

/// The formats requested, each once in the order given.
pub(crate) fn formats(requested: Vec<Format>, limits: &Limits) -> Result<Vec<Format>, ApiError> {
    let formats = if requested.is_empty() {
        limits.default_formats.clone()
    } else {
        dedupe_formats(requested)
    };
    if formats.is_empty() {
        return Err(ApiError::bad_request(
            "invalid_formats",
            "formats is required: this deployment has no default formats",
        ));
    }
    Ok(formats)
}

/// The country a request names, as its code, upper case.
pub(crate) fn country(named: Option<String>) -> Result<Option<String>, ApiError> {
    named.map(|c| normalize_country(&c)).transpose()
}

fn url_error(err: UrlError) -> ApiError {
    match err {
        UrlError::PrivateHost(_) => ApiError::bad_request("forbidden_host", err.to_string()),
        UrlError::Refused(_) => {
            ApiError::bad_request("refused_url", nr_shared::error::chain(&err).to_string())
        }
        UrlError::Invalid(_) | UrlError::NoScheme | UrlError::Scheme(_) | UrlError::NoHost => {
            ApiError::bad_request("invalid_url", err.to_string())
        }
    }
}

/// Keep the first occurrence of each format, in request order.
pub(crate) fn dedupe_formats(formats: Vec<Format>) -> Vec<Format> {
    let mut out = Vec::with_capacity(formats.len());
    for f in formats {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

/// ISO 3166-1 alpha-2, upper-cased.
fn normalize_country(raw: &str) -> Result<String, ApiError> {
    country_code(raw).ok_or_else(|| {
        ApiError::bad_request(
            "invalid_country",
            "country must be an ISO 3166-1 alpha-2 code",
        )
    })
}

/// A country's ISO 3166-1 alpha-2 code as written (any case, spaces around), upper-cased.
pub(crate) fn country_code(raw: &str) -> Option<String> {
    let c = raw.trim();
    (c.len() == 2 && c.bytes().all(|b| b.is_ascii_alphabetic())).then(|| c.to_ascii_uppercase())
}

#[cfg(test)]
#[path = "../../tests/unit/helpers/validation.rs"]
mod tests;
