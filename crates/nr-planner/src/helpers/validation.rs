//! Request validation: everything that can be decided from the request alone, before any I/O.
//! Anything rejected here never costs a task.

use nr_shared::api::{ParseForm, ScrapeRequest, UploadedFile};
use nr_shared::config::ResultsSection;
use nr_shared::model::{Action, Country, Format, Selectors, TaskTypeSpec};
use nr_shared::site::{NormalizedUrl, UrlCleaner, UrlError};

use super::{actions, selectors};
use crate::config::Deadlines;
use crate::services::addresses::{self, AddressError};
use nr_shared::http::ApiError;

/// Bounds applied to client-controlled values.
#[derive(Debug, Clone)]
pub struct Limits {
    /// The time each type of task is given (`planner.deadline_ms`).
    pub deadlines: Deadlines,
    /// The formats of a request that names none (`planner.default_formats`).
    pub default_formats: Vec<Format>,
    /// The oldest stored page a scrape may take: how long a finished task's files are kept
    /// (`results.keep_days`), in ms.
    pub max_age_most_ms: u64,
    /// The oldest stored page a scrape whose request names none takes
    /// (`planner.default_max_age_ms`; 0: none).
    pub default_max_age_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            deadlines: Deadlines::default(),
            default_formats: Vec::new(),
            max_age_most_ms: ResultsSection::default().keep_ms(),
            default_max_age_ms: 0,
        }
    }
}

/// A request that passed validation, with values already normalized.
#[derive(Debug, Clone)]
pub(crate) struct ValidRequest {
    /// What the task is: a scrape, or a parent with its own fields.
    pub type_spec: TaskTypeSpec,
    pub url: NormalizedUrl,
    pub original_url: String,
    pub formats: Vec<Format>,
    pub sync: bool,
    pub country: Option<Country>,
    pub actions: Vec<Action>,
    pub selectors: Selectors,
    /// The time its request gives it (a scrape's, a crawl's, a map's or a batch's `timeout_ms`,
    /// checked); none: the time its type is given (`planner.deadline_ms`).
    pub timeout_ms: Option<u64>,
    /// The oldest stored page a scrape's request takes (`max_age_ms`, checked); none: the
    /// deployment's (`planner.default_max_age_ms`). A parent's request names none.
    pub max_age_ms: Option<u64>,
}

/// Validate and normalize (the URL cleaned by `cleaner`).
pub(crate) fn validate(
    req: ScrapeRequest,
    limits: &Limits,
    allow_private: bool,
    cleaner: &dyn UrlCleaner,
) -> Result<ValidRequest, ApiError> {
    req.check()
        .map_err(|refused| ApiError::bad_request(refused.code(), refused.to_string()))?;
    let url = address(&req.url, allow_private, cleaner)?;
    let formats = page(req.formats, &req.actions, &req.selectors, limits)?;
    let country = country(req.country)?;
    let max_age_ms = max_age(req.max_age_ms, limits)?;
    Ok(ValidRequest {
        type_spec: TaskTypeSpec::Scrape,
        url,
        original_url: req.url,
        formats,
        sync: req.sync,
        country,
        actions: req.actions,
        selectors: req.selectors,
        timeout_ms: req.timeout_ms,
        max_age_ms,
    })
}

/// The oldest stored page a scrape asks for, from 0 to how long a finished task's files are kept.
fn max_age(asked: Option<u64>, limits: &Limits) -> Result<Option<u64>, ApiError> {
    match asked {
        Some(ms) if ms > limits.max_age_most_ms => Err(ApiError::bad_request(
            "invalid_max_age",
            format!(
                "max_age_ms must be from 0 to {} (results.keep_days, in ms): an older page's files \
                 are gone (got {ms})",
                limits.max_age_most_ms
            ),
        )),
        asked => Ok(asked),
    }
}

/// A parse's form that passed validation: its file, its formats each once in the order given
/// (none: the deployment's default), and its time within its bounds.
#[derive(Debug, Clone)]
pub(crate) struct ValidUpload {
    pub file: UploadedFile,
    pub formats: Vec<Format>,
    pub sync: bool,
    /// The time its form gives it, checked; none: the time a parse is given
    /// (`planner.deadline_ms.parse`).
    pub timeout_ms: Option<u64>,
}

/// Validate a parse's form: what can be decided of it alone.
pub(crate) fn upload(form: ParseForm, limits: &Limits) -> Result<ValidUpload, ApiError> {
    form.check()
        .map_err(|refused| ApiError::bad_request(refused.code(), refused.to_string()))?;
    Ok(ValidUpload {
        file: form.file,
        formats: formats(form.formats, limits)?,
        sync: form.sync,
        timeout_ms: form.timeout_ms,
    })
}

/// What a page is asked for (a scrape's, or each page of a batch's), checked: its formats, each
/// once in the order given (none: the deployment's default), its actions and its selectors.
pub(crate) fn page(
    formats: Vec<Format>,
    actions: &[Action],
    selectors: &Selectors,
    limits: &Limits,
) -> Result<Vec<Format>, ApiError> {
    let formats = self::formats(formats, limits)?;
    actions::check(actions, limits.deadlines.scrape)
        .map_err(|why| ApiError::bad_request("invalid_actions", why))?;
    selectors::check(selectors, actions)
        .map_err(|why| ApiError::bad_request("invalid_selectors", why))?;
    Ok(formats)
}

/// A requested address, written the planner's one way ([`addresses::write`]: cleaned by
/// `cleaner` and made canonical), as an address a parent finds is.
pub(crate) fn address(
    raw: &str,
    allow_private: bool,
    cleaner: &dyn UrlCleaner,
) -> Result<NormalizedUrl, ApiError> {
    addresses::write(raw, allow_private, cleaner).map_err(|err| match err {
        AddressError::TooLong => ApiError::bad_request("invalid_url", err.to_string()),
        AddressError::Url(err) => url_error(err),
    })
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

/// The country a request names, read once ([`Country::parse`]).
pub(crate) fn country(named: Option<String>) -> Result<Option<Country>, ApiError> {
    named
        .map(|c| {
            Country::parse(&c).map_err(|_| {
                ApiError::bad_request(
                    "invalid_country",
                    "country must be an ISO 3166-1 alpha-2 code",
                )
            })
        })
        .transpose()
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

#[cfg(test)]
#[path = "../../tests/unit/helpers/validation.rs"]
mod tests;
