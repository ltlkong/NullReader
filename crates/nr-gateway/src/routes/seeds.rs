//! Seed data, whatever its kind, the worker's.

use axum::extract::{Request, State};
use axum::response::Response;
use nr_shared::api::{BODY_LIMIT_BYTES, ErrorBody, Page, PageQuery, SET_LIMIT_BYTES, paths};
use nr_shared::seed::{NamedSet, SetApplied, SetUpload};

use crate::app::AppState;

#[utoipa::path(
    get,
    path = paths::SEEDS,
    operation_id = "list_seeds",
    tag = "Seeds",
    summary = "List a kind of seed data",
    description = "Lists one kind of seed data as stored: its sets (`worker.seeds.<kind>`), in \
        the order the services that take the kind merge them, each with its files by name, a page at a time: \
        ask with `limit` (1 to 1,000, 100 when left out) and, for every page after the first, `after`, \
        the `next` of the page before (the name of its last set); `next` is null on the last page. `judge`: the page \
        detection rules and what they name (`rules.yaml`, `conditions.yaml`, `lists.yaml`, `vendors.yaml`, \
        `checks.yaml`, `activity.yaml`, `probe.yaml`) and the interception's request rules \
        (`interception.yaml`); `actions`: the action programs (`consent.yaml`, `market.yaml`) and the hand's \
        strokes (`hand.yaml`, in one set); `planner`: the \
        site actions a request that sends none runs, by its address (`sites.yaml`); `parser`: the parts of a \
        page the parsers read apart from its content (`parts.yaml`, in one set); `url-clean`: the URL cleaning \
        rules (`rules.json`). A set is replaced whole by `PUT /v1/seeds/{kind}/{set}`. Data a service fetches \
        (`block-lists` and `notice-lists`, the filter lists' texts, which the worker downloads from the addresses \
        its configuration names) is no set and is not listed: it is answered `400` (`fetched_seed_kind`).",
    params(
        ("kind" = String, Path, description = "The kind, as `worker.seeds` names it: `judge`, `actions`, `planner`, `parser` or `url-clean`."),
        PageQuery,
    ),
    responses(
        (status = 200, description = "A page of the kind's sets, in their order.", body = Page<NamedSet>),
        (status = 400, description = "The kind's name is not valid (`invalid_seed_set_name`), the kind is fetched data (`fetched_seed_kind`), or the query is not: `invalid_limit` (`limit` outside 1 to 1,000), `invalid_after` (`after` is no `next` a page gave), or `invalid_query` (a parameter of the wrong type, or one the query does not have).", body = ErrorBody),
        (status = 404, description = "No set of that kind is stored (`not_found`).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Valkey is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn list(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, BODY_LIMIT_BYTES).await
}

#[utoipa::path(
    put,
    path = paths::SEED_SET,
    operation_id = "replace_seed_set",
    tag = "Seeds",
    summary = "Replace one set of a kind of seed data",
    description = "Replaces one whole seed set of a kind by the uploaded one. A set is what one entry of \
        `worker.seeds.<kind>` names; its files are given here by name with their text, and a file left out is \
        one the set does not have afterwards (`GET /v1/seeds/{kind}` lists the files each set has). The \
        set is not checked when it is stored: it takes the place of the stored one in one step, as given, and the \
        services that take the kind (the scrapers the judge's and the actions', the planner and the parsers \
        their own, every service that cleans addresses the URL cleaning rules') check it with the other sets of its kind as \
        they take it, as when they start (a file the kind does not have, YAML that does not read, an id \
        written twice, a name declared nowhere, a pattern, selector, expression or step that does not \
        compile). Sets that check are worked by from then on, and nothing restarts; sets that do not are \
        refused there, each such service logging an error that names the set and why, and keeping what it \
        works by. A set's directory is only its starting content: once a set is stored, a worker that starts \
        does not read its files again. There is no partial update and no delete; the body is at most 4 MiB.",
    params(
        ("kind" = String, Path, description = "The kind, as `worker.seeds` names it."),
        ("set" = String, Path, description = "The set's name, as `worker.seeds.<kind>` names it: 1-64 of a-z, 0-9, `-`, `_`."),
    ),
    request_body = SetUpload,
    responses(
        (status = 200, description = "The set was replaced; the kind's new version.", body = SetApplied),
        (status = 400, description = "A name is not valid (`invalid_seed_set_name`), the kind is fetched data, downloaded and never uploaded (`fetched_seed_kind`), or the body is not JSON or does not fit the schema (`invalid_body`).", body = ErrorBody),
        (status = 404, description = "No set of that name is stored for the kind (`not_found`).", body = ErrorBody),
        (status = 413, description = "The body is larger than 4 MiB (`body_too_large`).", body = ErrorBody),
        (status = 415, description = "The body is not `application/json` (`unsupported_media_type`).", body = ErrorBody),
        (status = 502, description = "The gateway cannot reach the worker, or the worker gave no answer (`upstream_unavailable`).", body = ErrorBody),
        (status = 503, description = "Valkey is unavailable (`dependency_unavailable`) or the gateway is overloaded (`overloaded`).", body = ErrorBody),
        (status = 504, description = "The worker did not answer within the gateway's time (`upstream_timeout`).", body = ErrorBody),
    )
)]
pub(super) async fn replace(State(state): State<AppState>, req: Request) -> Response {
    state.worker.forward(req, SET_LIMIT_BYTES).await
}
