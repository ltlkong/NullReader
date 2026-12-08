//! The routing table and the API document against the router that serves them.

use std::collections::BTreeSet;
use std::time::Duration;

use axum::body::Body;
use axum::http::Request;
use axum::response::Response;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;
use crate::services::scripted_upstream::{ScriptedUpstream, unreachable};
use crate::services::{Upstream, client};

/// Every `/v1` route: its method, its path as the document writes it, a request to it as a client
/// makes one, and the service whose work it is.
const TABLE: &[(&str, &str, &str, &str)] = &[
    ("POST", "/v1/scrape", "/v1/scrape", "planner"),
    ("POST", "/v1/crawl", "/v1/crawl", "planner"),
    ("POST", "/v1/map", "/v1/map", "planner"),
    ("POST", "/v1/search", "/v1/search", "planner"),
    ("POST", "/v1/batch/scrape", "/v1/batch/scrape", "planner"),
    ("POST", "/v1/parse", "/v1/parse", "planner"),
    ("GET", "/v1/capabilities", "/v1/capabilities", "planner"),
    ("GET", "/v1/tasks", "/v1/tasks", "worker"),
    (
        "GET",
        "/v1/tasks/{id}",
        "/v1/tasks/0193a0b4-7c2e-7d1a-9f00-000000000001",
        "worker",
    ),
    (
        "GET",
        "/v1/tasks/{id}/detail",
        "/v1/tasks/0193a0b4-7c2e-7d1a-9f00-000000000001/detail",
        "worker",
    ),
    (
        "GET",
        "/v1/blobs/{key}",
        "/v1/blobs/a/20261129/t/0/text-a.txt",
        "worker",
    ),
    ("GET", "/v1/seeds/{kind}", "/v1/seeds/judge", "worker"),
    (
        "PUT",
        "/v1/seeds/{kind}/{set}",
        "/v1/seeds/judge/base",
        "worker",
    ),
    ("GET", "/v1/proxies", "/v1/proxies", "worker"),
    ("POST", "/v1/proxies", "/v1/proxies", "worker"),
    ("GET", "/v1/proxies/{id}", "/v1/proxies/isp-1", "worker"),
    ("DELETE", "/v1/proxies/{id}", "/v1/proxies/isp-1", "worker"),
];

/// The gateway's state, forwarding to `planner` and `worker`.
fn state(planner: &str, worker: &str) -> AppState {
    let http = client().unwrap();
    let timeout = Duration::from_secs(125);
    AppState {
        planner: Upstream::new("planner", planner, http.clone(), timeout),
        worker: Upstream::new("worker", worker, http, timeout),
    }
}

/// The gateway, with a scripted service for each.
async fn gateway() -> (Router, ScriptedUpstream, ScriptedUpstream) {
    let planner = ScriptedUpstream::echo("planner").await;
    let worker = ScriptedUpstream::echo("worker").await;
    let app = router(
        state(&planner.url, &worker.url),
        16,
        2,
        Vec::new(),
        CancellationToken::new(),
    );
    (app, planner, worker)
}

async fn read(resp: Response) -> (StatusCode, axum::http::HeaderMap, String) {
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = axum::body::to_bytes(resp.into_body(), 4 << 20)
        .await
        .unwrap();
    (status, headers, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn each_public_path_reaches_its_service_as_it_came() {
    let (app, planner, worker) = gateway().await;
    for &(method, _, uri, service) in TABLE {
        let with_body = matches!(method, "POST" | "PUT");
        let body = if with_body {
            format!(r#"{{"sent_to":"{uri}"}}"#)
        } else {
            String::new()
        };
        let req = Request::builder()
            .method(method)
            .uri(format!("{uri}?asked=as%20it%20came"))
            .header("content-type", "application/json")
            .header("x-custom", "kept")
            .body(Body::from(body.clone()))
            .unwrap();
        let (status, headers, answered) = read(app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::IM_A_TEAPOT, "{method} {uri}");
        assert_eq!(headers["x-upstream"], service, "{method} {uri}");
        assert_eq!(headers["x-answer"], "as-it-came", "{method} {uri}");
        assert_eq!(answered, body, "{method} {uri}");

        let heard = match service {
            "planner" => planner.heard(),
            _ => worker.heard(),
        };
        let heard = heard.last().unwrap();
        assert_eq!(heard.method, method);
        assert_eq!(heard.uri, format!("{uri}?asked=as%20it%20came"));
        assert_eq!(heard.headers["content-type"], "application/json");
        assert_eq!(heard.headers["x-custom"], "kept");
        // Named by the gateway, and heard under that name.
        assert_eq!(heard.headers["x-request-id"], headers["x-request-id"]);
        assert_eq!(heard.body, body.as_bytes());
    }
    let to = |service: &str| TABLE.iter().filter(|r| r.3 == service).count();
    assert_eq!(planner.heard().len(), to("planner"));
    assert_eq!(worker.heard().len(), to("worker"));
}

#[test]
fn the_table_is_every_documented_route() {
    let table: BTreeSet<(String, String)> = TABLE
        .iter()
        .map(|(method, path, _, _)| (method.to_lowercase(), (*path).to_owned()))
        .collect();
    let json = serde_json::to_value(document()).unwrap();
    let documented: BTreeSet<(String, String)> = json["paths"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(path, _)| path.starts_with("/v1/"))
        .flat_map(|(path, item)| {
            item.as_object()
                .unwrap()
                .keys()
                .map(move |method| (method.clone(), path.clone()))
        })
        .collect();
    assert_eq!(table, documented);
}

#[tokio::test]
async fn the_gateway_answers_its_own_paths_itself() {
    let (app, planner, worker) = gateway().await;
    let call = |method: &str, uri: &str| {
        let req = Request::builder()
            .method(method)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let app = app.clone();
        async move { read(app.oneshot(req).await.unwrap()).await }
    };
    let (status, _, body) = call("GET", "/healthz").await;
    assert_eq!((status, body.as_str()), (StatusCode::OK, "ok"));
    let (status, _, _) = call("GET", "/v1/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, body) = call("GET", "/v1/nothing").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["error"]["code"], "not_found");
    let (status, _, _) = call("PATCH", "/v1/scrape").await;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert!(planner.heard().is_empty());
    assert!(worker.heard().is_empty());
}

#[tokio::test]
async fn a_service_that_cannot_be_reached_is_a_bad_gateway() {
    let app = router(
        state(&unreachable().await, &unreachable().await),
        16,
        2,
        Vec::new(),
        CancellationToken::new(),
    );
    for (uri, service) in [("/v1/capabilities", "planner"), ("/v1/proxies", "worker")] {
        let req = Request::get(uri).body(Body::empty()).unwrap();
        let (status, _, body) = read(app.clone().oneshot(req).await.unwrap()).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{uri}");
        assert_eq!(
            serde_json::from_str::<Value>(&body).unwrap(),
            json!({"error": {
                "code": "upstream_unavailable",
                "message": format!("the {service} cannot be reached, retry later"),
            }})
        );
    }
}

/// The whole document, built the way `router` builds it.
fn document() -> utoipa::openapi::OpenApi {
    let (_, mut v1_doc) = v1_api().split_for_parts();
    let (_, upload_doc) = upload_api().split_for_parts();
    v1_doc.merge(upload_doc);
    let (_, health_doc) = health_api().split_for_parts();
    docs::document(v1_doc, health_doc)
}

/// The routes an axum router serves, read from its `Debug` output (axum has no public listing).
fn served_paths<S>(router: &Router<S>) -> BTreeSet<String> {
    const TABLE: &str = "node: Node { paths: {";
    let dump = format!("{router:?}");
    let start = dump.find(TABLE).expect("path table") + TABLE.len();
    let end = start + dump[start..].find("\"} }").expect("end of table");
    // The table reads `RouteId(1): "/path", RouteId(2): "/other"`.
    dump[start..end]
        .split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// Axum's wildcard `{*key}` is described by OpenAPI as `{key}`.
fn openapi_form(path: &str) -> String {
    path.replace("{*", "{")
}

#[test]
fn every_served_route_is_documented() {
    let (v1, _) = v1_api().split_for_parts();
    let (upload, _) = upload_api().split_for_parts();
    let (health, _) = health_api().split_for_parts();
    let served: BTreeSet<String> = served_paths(&v1)
        .union(&served_paths(&upload))
        .cloned()
        .collect::<BTreeSet<String>>()
        .union(&served_paths(&health))
        .map(|p| openapi_form(p))
        .collect();
    let documented: BTreeSet<String> = document().paths.paths.keys().cloned().collect();

    assert_eq!(
        served, documented,
        "the router and the document must list the same paths"
    );
    for expected in [
        "/v1/scrape",
        "/v1/crawl",
        "/v1/map",
        "/v1/search",
        "/v1/batch/scrape",
        "/v1/parse",
        "/v1/tasks",
        "/v1/tasks/{id}",
        "/v1/tasks/{id}/detail",
        "/v1/blobs/{key}",
        "/v1/capabilities",
        "/v1/proxies",
        "/v1/proxies/{id}",
        "/v1/seeds/{kind}",
        "/v1/seeds/{kind}/{set}",
        "/healthz",
    ] {
        assert!(served.contains(expected), "{expected} is not served");
    }
    // Storage keys contain slashes, so the router must take the whole tail.
    assert!(served_paths(&v1).contains("/v1/blobs/{*key}"));
}

#[test]
fn every_operation_is_described() {
    let json = serde_json::to_value(document()).unwrap();
    for (path, item) in json["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            assert!(op["summary"].is_string(), "{method} {path}: no summary");
            assert!(
                op["description"].is_string(),
                "{method} {path}: no description"
            );
            assert!(
                op["responses"].as_object().is_some_and(|r| !r.is_empty()),
                "{method} {path}: no responses"
            );
        }
    }
}

#[test]
fn every_operation_has_an_id_of_its_own() {
    // OpenAPI requires unique ids; a client generator merges operations that share one.
    let json = serde_json::to_value(document()).unwrap();
    let mut seen = BTreeSet::new();
    for (path, item) in json["paths"].as_object().unwrap() {
        for (method, op) in item.as_object().unwrap() {
            let id = op["operationId"].as_str().unwrap_or_default().to_owned();
            assert!(
                seen.insert(id.clone()),
                "{method} {path}: operationId `{id}` taken"
            );
        }
    }
}

async fn get(app: &Router, uri: &str) -> (StatusCode, String, String) {
    let resp = app
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = resp.status();
    let content_type = resp
        .headers()
        .get("content-type")
        .map_or_default(|v| v.to_str().unwrap().to_owned());
    let bytes = axum::body::to_bytes(resp.into_body(), 4 << 20)
        .await
        .unwrap();
    (
        status,
        content_type,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

#[tokio::test]
async fn serves_the_document_and_the_reference_page() {
    let app = docs::router(document());

    let (status, content_type, body) = get(&app, "/v1/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        content_type.starts_with("application/json"),
        "{content_type}"
    );
    let doc: Value = serde_json::from_str(&body).unwrap();
    assert!(doc["openapi"].as_str().unwrap().starts_with("3.1"));
    for path in [
        "/v1/scrape",
        "/v1/crawl",
        "/v1/map",
        "/v1/search",
        "/v1/batch/scrape",
    ] {
        assert!(doc["paths"][path]["post"].is_object(), "{path}");
    }

    let (status, content_type, body) = get(&app, "/docs").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.starts_with("text/html"), "{content_type}");
    assert!(body.contains("<html"));
    assert!(body.contains("@scalar/api-reference@"), "pinned");
    assert!(body.contains("nr-pv"), "preview panel");
    for left in ["{{css}}", "{{js}}", "$spec", "$title"] {
        assert!(!body.contains(left), "{left}");
    }
}

#[test]
fn proxy_schemas_carry_the_group_and_the_marks() {
    let doc = serde_json::to_value(document()).unwrap();
    let schemas = &doc["components"]["schemas"];
    assert!(schemas["ProxySeed"]["properties"]["group"].is_object());
    assert!(
        !schemas["ProxySeed"]["required"]
            .as_array()
            .unwrap()
            .contains(&json!("group")),
        "optional"
    );
    assert_eq!(
        schemas["ProxyStatus"]["allOf"][1]["properties"]["marks"]["$ref"],
        "#/components/schemas/SeedMarks"
    );
    for field in [
        "down_until_ms",
        "held_up_until_ms",
        "slowed",
        "refused",
        "left_out",
    ] {
        assert!(
            schemas["SeedMarks"]["properties"][field].is_object(),
            "{field}"
        );
    }
    let state = &schemas["ProxyState"]["allOf"][1]["properties"];
    assert!(state["exit_place"].is_object(), "{state}");
    for field in ["country", "timezone", "location"] {
        assert!(
            schemas["ExitPlace"]["properties"][field].is_object(),
            "{field}"
        );
    }
    // The list is answered a page at a time: a page of seeds.
    let listed = &doc["paths"]["/v1/proxies"]["get"]["responses"]["200"]["content"]["application/json"]
        ["schema"];
    let page = match listed["$ref"].as_str() {
        Some(at) => &schemas[at.rsplit('/').next().unwrap()],
        None => listed,
    };
    // Each item is a seed as `ProxyStatus` shows it: its state and its marks.
    let item = &page["properties"]["items"]["items"]["allOf"];
    assert_eq!(item[0]["$ref"], "#/components/schemas/ProxyState", "{page}");
    assert_eq!(
        item[1]["properties"]["marks"]["$ref"], "#/components/schemas/SeedMarks",
        "{page}"
    );
    let read = &doc["paths"]["/v1/proxies/{id}"]["get"]["responses"]["200"]["content"]["application/json"]
        ["schema"]["$ref"];
    assert_eq!(read, "#/components/schemas/ProxyStatus");
}

#[test]
fn the_tasks_are_listed_a_page_at_a_time() {
    let doc = serde_json::to_value(document()).unwrap();
    let list = &doc["paths"]["/v1/tasks"]["get"];
    let params: BTreeSet<(String, String)> = list["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["name"].as_str().unwrap().to_owned(),
                p["in"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        params,
        BTreeSet::from([
            ("limit".to_owned(), "query".to_owned()),
            ("after".to_owned(), "query".to_owned()),
        ])
    );
    let page = &list["responses"]["200"]["content"]["application/json"]["schema"];
    let page = match page["$ref"].as_str() {
        Some(name) => {
            &doc["components"]["schemas"][name.trim_start_matches("#/components/schemas/")]
        }
        None => page,
    };
    assert!(page["properties"]["next"].is_object(), "{page}");
    // The page's item is written out in it.
    let summary = &page["properties"]["items"]["items"]["properties"];
    for field in [
        "task_id",
        "type",
        "url",
        "parent_id",
        "status",
        "created_at_ms",
        "finished_at_ms",
        "total_ms",
        "error",
    ] {
        assert!(summary[field].is_object(), "{field}");
    }
}

#[test]
fn blobs_are_sandboxed() {
    let res = blobs::sandboxed(Response::new(Body::empty()));
    assert_eq!(res.headers()["content-security-policy"], "sandbox");
    assert_eq!(res.headers()["x-content-type-options"], "nosniff");
}

#[tokio::test]
async fn an_upload_has_its_own_body_limit() {
    let (app, planner, _) = gateway().await;
    let sent = |uri: &str, body: Vec<u8>, declared: usize| {
        let req = Request::post(uri)
            .header("content-type", "multipart/form-data; boundary=x")
            .header("content-length", declared)
            .body(Body::from(body))
            .unwrap();
        let app = app.clone();
        async move { read(app.oneshot(req).await.unwrap()).await }
    };
    // A form of a mebibyte is forwarded to the planner as it came, where a scrape's body of that
    // size is not.
    let mebibyte = vec![b'x'; 1 << 20];
    let (status, _, _) = sent("/v1/parse", mebibyte.clone(), 1 << 20).await;
    assert_eq!(status, StatusCode::IM_A_TEAPOT);
    assert_eq!(planner.heard().last().unwrap().body, mebibyte);
    let (status, _, _) = sent("/v1/scrape", mebibyte, 1 << 20).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    // One past 64 MiB is refused before it is read.
    let (status, _, body) = sent("/v1/parse", Vec::new(), (64 << 20) + 1).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let body: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(body["error"]["code"], "body_too_large");
    assert_eq!(planner.heard().len(), 1);
}

#[test]
fn the_parse_form_is_documented_as_a_multipart_form() {
    let doc = serde_json::to_value(document()).unwrap();
    let body = &doc["paths"]["/v1/parse"]["post"]["requestBody"]["content"]["multipart/form-data"];
    assert_eq!(body["schema"]["$ref"], "#/components/schemas/ParseForm");
    let form = &doc["components"]["schemas"]["ParseForm"]["properties"];
    assert_eq!(form["file"]["format"], "binary", "{form}");
    for part in ["formats", "sync", "timeout_ms"] {
        assert!(form[part].is_object(), "{part}");
    }
}
