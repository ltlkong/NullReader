//! `/v1/proxies`, the worker's: proxy seed management (create, read, delete).

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, ErrorBody, Page, PageQuery, paths};
use nr_shared::model::ProxySeed;
use nr_shared::proxy_pool::{ProxyState, ProxyStatus};

use crate::app::AppState;

const SEED_ID: &str = "Seed id: 1-128 of letters, digits, `-`, `_`, `.`; not only dots.";

#[utoipa::path(
    get,
    path = paths::PROXIES,
    operation_id = "list_proxies",
    tag = "Proxies",
    summary = "List proxy seeds",
    description = "Lists every proxy seed with its latest health check and the marks finished steps left on it \
        (`marks`: down on every site, slowed by a site's rate limit, refused by a site that blamed it, its group left out on a site; each until a time), \
        in the order of their ids, a page at a time: ask with `limit` (1 to 1,000, 100 when left out) and, for every page after the first, `after`, \
        the `next` of the page before (the id of its last seed); `next` is null on the last page. \
        Marks are read only: they end by themselves. Credentials in proxy URLs are masked (`***`).",
    params(PageQuery),
    responses(
        (status = 200, description = "A page of seeds, the built-in `local` seed among them.", body = Page<ProxyStatus>),
        (status = 400, description = "The query is not valid: `invalid_limit` (`limit` outside 1 to 1,000), `invalid_after` (`after` is no `next` a page gave), or `invalid_query` (a parameter of the wrong type, or one the query does not have).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Valkey is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn list(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, BODY_LIMIT_BYTES).await
}

#[utoipa::path(
    get,
    path = paths::PROXY,
    operation_id = "get_proxy",
    tag = "Proxies",
    summary = "Get a proxy seed",
    description = "Returns one proxy seed with its latest health check and the marks on it now (see the list). \
        Credentials in the proxy URL are masked (`***`).",
    params(("id" = String, Path, description = SEED_ID)),
    responses(
        (status = 200, description = "The seed.", body = ProxyStatus),
        (status = 400, description = "The id is not valid (`invalid_proxy_id`).", body = ErrorBody),
        (status = 404, description = "No such seed (`not_found`).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Valkey is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn read(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, BODY_LIMIT_BYTES).await
}

/// 201 with the stored seed, not checked yet.
#[utoipa::path(
    post,
    path = paths::PROXIES,
    operation_id = "create_proxy",
    tag = "Proxies",
    summary = "Create a proxy seed",
    description = "Stores a proxy seed and returns it as stored. A worker checks it at once; its health \
        shows when the seed is read after that. There is no update: creating a seed with an existing id \
        redefines it, keeping its check counters (a new kind or URL is another exit: what was measured of the \
        old one is dropped until it is checked). A `rotating` seed's `url` must contain `{session}`; an `isp` \
        seed's must not; a `local` seed has no `url`. `group` optionally names the seeds of one provider that \
        sites tend to judge together; without it the seed is a group of its own. Credentials in the returned \
        URL are masked (`***`).",
    request_body = ProxySeed,
    responses(
        (status = 201, description = "The stored seed, not checked yet.", body = ProxyState),
        (status = 400, description = "The seed is not valid (`invalid_proxy`, or `invalid_body`: not JSON, or not fitting the schema).", body = ErrorBody),
        (status = 413, description = "The request body is too large (`body_too_large`).", body = ErrorBody),
        (status = 415, description = "The body is not `application/json` (`unsupported_media_type`).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Valkey is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn create(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, BODY_LIMIT_BYTES).await
}

/// 204, or 404 for an unknown seed.
#[utoipa::path(
    delete,
    path = paths::PROXY,
    operation_id = "delete_proxy",
    tag = "Proxies",
    summary = "Delete a proxy seed",
    description = "Deletes a proxy seed. The sessions captured through it leave the session pool.",
    params(("id" = String, Path, description = SEED_ID)),
    responses(
        (status = 204, description = "The seed was deleted."),
        (status = 400, description = "The id is not valid (`invalid_proxy_id`).", body = ErrorBody),
        (status = 404, description = "No such seed (`not_found`).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Valkey is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn delete(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, BODY_LIMIT_BYTES).await
}
