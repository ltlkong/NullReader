//! The paths of the API's routes, one definition for the routers that serve them and the clients
//! that call them.

use std::fmt::Display;

/// A service's address as configured, written with no slash at its end, so that a path is added to
/// it as it is.
pub fn base(address: &str) -> &str {
    address.trim_end_matches('/')
}

/// `POST`: a scrape task made.
pub const SCRAPE: &str = "/v1/scrape";
/// `POST`: a crawl task made.
pub const CRAWL: &str = "/v1/crawl";
/// `POST`: a map task made.
pub const MAP: &str = "/v1/map";
/// `POST`: a search task made.
pub const SEARCH: &str = "/v1/search";
/// `POST`: a batch scrape task made.
pub const BATCH_SCRAPE: &str = "/v1/batch/scrape";
/// `POST`: a parse task made of an uploaded file.
pub const PARSE: &str = "/v1/parse";
/// `GET`: what the deployment can do.
pub const CAPABILITIES: &str = "/v1/capabilities";
/// `GET`: the tasks, a page at a time.
pub const TASKS: &str = "/v1/tasks";
/// `GET`: a task.
pub const TASK: &str = "/v1/tasks/{id}";
/// `GET`: what happened in a task.
pub const TASK_DETAIL: &str = "/v1/tasks/{id}/detail";
/// `GET`: a task's file by its storage key.
pub const BLOB: &str = "/v1/blobs/{*key}";
/// `GET`: a kind of seed data, its sets a page at a time.
pub const SEEDS: &str = "/v1/seeds/{kind}";
/// `PUT`: one set of a kind of seed data replaced.
pub const SEED_SET: &str = "/v1/seeds/{kind}/{set}";
/// `GET`: the proxy seeds, a page at a time; `POST`: one made.
pub const PROXIES: &str = "/v1/proxies";
/// `GET`: a proxy seed; `DELETE`: one deleted.
pub const PROXY: &str = "/v1/proxies/{id}";
/// `GET`: whether the service is alive.
pub const HEALTH: &str = "/healthz";

/// The worker's internal route: `PUT` an object into storage, `GET` it back (any key).
pub const INTERNAL_BLOB: &str = "/internal/blobs/{*key}";
/// The worker's internal route: `PUT` a session bundle.
pub const INTERNAL_SESSION: &str = "/internal/sessions/{*key}";

/// [`TASK`] of task `id`.
pub fn task(id: impl Display) -> String {
    TASK.replace("{id}", &id.to_string())
}

/// [`TASK_DETAIL`] of task `id`.
pub fn task_detail(id: impl Display) -> String {
    TASK_DETAIL.replace("{id}", &id.to_string())
}

/// [`BLOB`] of `key`.
pub fn blob(key: &str) -> String {
    BLOB.replace("{*key}", key)
}

/// A storage key's shape, the gateway's and its clients' one rule: put into [`BLOB`], it names that
/// route and no other (no `..`, no empty part, no `?` or `#`), and is at most 256 bytes long.
pub fn is_blob_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 256
        && !key.contains("..")
        && !key.contains("//")
        && !key.starts_with('/')
        && !key.ends_with('/')
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
}

/// [`PROXY`] of seed `id`.
pub fn proxy(id: &str) -> String {
    PROXY.replace("{id}", id)
}

/// [`INTERNAL_BLOB`] of `key`.
pub fn internal_blob(key: &str) -> String {
    INTERNAL_BLOB.replace("{*key}", key)
}

/// [`INTERNAL_SESSION`] of `key`.
pub fn internal_session(key: &str) -> String {
    INTERNAL_SESSION.replace("{*key}", key)
}

#[cfg(test)]
#[path = "../../tests/unit/api/paths.rs"]
mod tests;
