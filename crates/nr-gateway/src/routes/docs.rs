//! `GET /v1/openapi.json` and `GET /docs`: the API description and its
//! Scalar reference page, built from the routes' `#[utoipa::path]` attributes,
//! with a panel that previews the files of the responses (`assets/docs`).

use axum::Json;
use axum::Router;
use axum::routing::get;
use utoipa::OpenApi;
use utoipa::openapi::OpenApi as Document;
use utoipa_scalar::{Scalar, Servable};

pub(super) const OPENAPI_PATH: &str = "/v1/openapi.json";
pub(super) const DOCS_PATH: &str = "/docs";

const PAGE: &str = include_str!("../../assets/docs/page.html");
const CSS: &str = include_str!("../../assets/docs/panel.css");
const MARKED: &str = include_str!("../../assets/docs/marked.umd.js");
const PURIFY: &str = include_str!("../../assets/docs/purify.min.js");
const PANEL: &str = include_str!("../../assets/docs/panel.js");

/// The reference page; Scalar still fills in `$title` and `$spec`.
fn page() -> String {
    let js = [MARKED, PURIFY, PANEL].join("\n;\n");
    PAGE.replace("{{css}}", CSS).replace("{{js}}", &js)
}

#[derive(OpenApi)]
#[openapi(
    info(
        title = "nullreader gateway",
        description = "Scrape web pages, crawl and map sites, search the web, and fetch the results.\n\n\
            `POST /v1/scrape` creates a task for a page and the formats you want; \
            `POST /v1/batch/scrape` one that scrapes each page of a list, each a scrape task of its \
            own; `POST /v1/crawl` one that collects a page and the pages of its site found from it, \
            each a scrape task of its own; `POST /v1/map` one that lists a site's addresses; \
            `POST /v1/search` one that lists a search engine's results for a query; \
            `POST /v1/parse` one that parses a file you upload into the formats you want. Responses \
            never contain page content: they \
            contain a storage key for each requested format (a map's or a search's, its list), and \
            you fetch the content with `GET /v1/blobs/{storage_key}`.",
    ),
    tags(
        (name = "Scrape", description = "Create scrape tasks."),
        (name = "Batch", description = "Scrape a list of pages: a scrape task of each."),
        (name = "Crawl", description = "Crawl a site from a page: a scrape task of each page collected."),
        (name = "Map", description = "List a site's addresses."),
        (name = "Search", description = "List a search engine's results for a query."),
        (name = "Parse", description = "Parse an uploaded file into formats."),
        (name = "Tasks", description = "Look up a task, its storage keys and what happened in it."),
        (name = "Blobs", description = "Download content by storage key."),
        (name = "Capabilities", description = "What can be requested right now."),
        (name = "Proxies", description = "Proxy seeds: create, read, delete."),
        (name = "Seeds", description = "Seed data scrapers work by (the detection rules, the action programs, the block lists): listed, and a set replaced whole."),
        (name = "Health", description = "Liveness."),
    )
)]
struct ApiDoc;

/// The base document (title, tags) with the paths of the given route sets.
pub(super) fn document(v1: Document, health: Document) -> Document {
    let mut doc = ApiDoc::openapi();
    doc.merge(v1);
    doc.merge(health);
    doc.info.license = None;
    doc.paths.paths = std::mem::take(&mut doc.paths.paths)
        .into_iter()
        .map(|(path, item)| (path.replace("{*", "{"), item))
        .collect();
    doc
}

pub(super) fn router(doc: Document) -> Router {
    let json = doc.clone();
    Router::new()
        .route(OPENAPI_PATH, get(move || async move { Json(json) }))
        .merge(
            Scalar::with_url(DOCS_PATH, doc)
                .title("nullreader API")
                .custom_html(page()),
        )
}
