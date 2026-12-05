//! What a client puts on the wire, as the shared capture endpoint records it, and the light
//! engine's request through this adaptor to that endpoint.

use std::sync::Arc;
use std::time::Duration;

use nr_scraper::interfaces::bundle::{Http2, Priority, SessionBundle, Transport};
use nr_scraper::interfaces::{EngineNotes, FetchContext, Traffic};
use nr_scraper::net::capture::{Captured, Endpoint, Reply};
use nr_scraper::{LightConfig, LightEngine, LightSizes};
use serde_json::Value;

use super::WreqClient;

/// What a client showed of itself on one request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Seen {
    pub(super) transport: Transport,
    /// Frame types up to the first request's HEADERS.
    frames: Vec<u8>,
    /// Regular headers in order, with their values.
    pub(super) headers: Vec<(String, String)>,
}

impl Seen {
    pub(super) fn of(captured: &Captured) -> Self {
        Self {
            transport: captured.transport(),
            frames: captured.preface.frames.clone(),
            headers: captured.request.regular(),
        }
    }

    /// A tls.peet.ws answer (`{"peet": ...}`) in the same form.
    pub(super) fn of_fixture(text: &str) -> Self {
        let fixture: Value = serde_json::from_str(text).unwrap();
        let peet = &fixture["peet"];
        let tls = &peet["tls"];
        let id = |name: &str| -> u16 {
            let (_, id) = name.trim_end_matches(')').rsplit_once('(').unwrap();
            id.parse().unwrap()
        };
        let groups = tls["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"].as_str().unwrap().starts_with("supported_groups"))
            .unwrap()["supported_groups"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g.as_str().unwrap())
            .filter(|g| !g.contains("GREASE"))
            .map(id)
            .collect();
        let (mut settings, mut window_update, mut frames) = (Vec::new(), 0, Vec::new());
        let (mut priority, mut headers) = (None, Vec::new());
        for frame in peet["http2"]["sent_frames"].as_array().unwrap() {
            match frame["frame_type"].as_str().unwrap() {
                "SETTINGS" => {
                    frames.push(0x4);
                    settings = frame["settings"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|s| {
                            let (name, value) = s.as_str().unwrap().split_once(" = ").unwrap();
                            let id = match name {
                                "HEADER_TABLE_SIZE" => 1,
                                "ENABLE_PUSH" => 2,
                                "MAX_CONCURRENT_STREAMS" => 3,
                                "INITIAL_WINDOW_SIZE" => 4,
                                "MAX_FRAME_SIZE" => 5,
                                "MAX_HEADER_LIST_SIZE" => 6,
                                other => panic!("setting {other}"),
                            };
                            (id, value.parse().unwrap())
                        })
                        .collect();
                }
                "WINDOW_UPDATE" => {
                    frames.push(0x8);
                    window_update = frame["increment"].as_u64().unwrap() as u32;
                }
                "HEADERS" => {
                    frames.push(0x1);
                    let p = &frame["priority"];
                    priority = Some(Priority {
                        weight: p["weight"].as_u64().unwrap() as u16,
                        depends_on: p["depends_on"].as_u64().unwrap() as u32,
                        exclusive: p["exclusive"].as_u64().unwrap() == 1,
                    });
                    headers = frame["headers"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|h| {
                            let (n, v) = h.as_str().unwrap().split_once(": ").unwrap();
                            (n.to_string(), v.to_string())
                        })
                        .collect();
                }
                other => panic!("frame {other}"),
            }
        }
        let pseudo_header_order = headers
            .iter()
            .filter_map(|(n, _): &(String, String)| n.strip_prefix(':').map(|n| &n[..1]))
            .collect::<Vec<_>>()
            .join(",");
        headers.retain(|(n, _)| !n.starts_with(':'));
        Self {
            transport: Transport {
                tls: nr_scraper::interfaces::bundle::Tls {
                    ja4_r: tls["ja4_r"].as_str().unwrap().to_string(),
                    groups,
                },
                http2: Http2 {
                    settings,
                    window_update,
                    pseudo_header_order,
                    headers_priority: priority,
                },
            },
            frames,
            headers,
        }
    }
}

pub(super) fn client() -> WreqClient {
    // The endpoint's certificate is its own.
    WreqClient {
        client: WreqClient::builder()
            .tls_cert_verification(false)
            .build()
            .unwrap(),
    }
}

pub(super) fn ctx(url: &str, session: Option<SessionBundle>) -> FetchContext {
    let job = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole",
        "url": url, "site": {"origin": url.trim_end_matches('/'), "template": null},
        "proxy": {"id": "local", "kind": "local", "url": null},
        "route": {"state": "new"}, "capture_session": false, "actions": [], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    FetchContext {
        job,
        session: session.map(Arc::new),
        claimed_at_ms: 0,
        files: Vec::new(),
        deadline: tokio::time::Instant::now() + Duration::from_secs(30),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

/// The light engine's request for `ctx` through this adaptor, as the endpoint saw it.
pub(super) async fn light_request(endpoint: &mut Endpoint, ctx: &FetchContext) -> Captured {
    let engine = LightEngine::new(
        client(),
        None,
        LightConfig::default(),
        LightSizes {
            steps: nr_testing::machine::places(1),
            warm_origins: 1 << 20,
        },
    )
    .unwrap();
    let engine = nr_testing::engine::Equipped::new(
        engine,
        nr_testing::judge::without_rules(std::sync::Arc::new(nr_testing::site::PassThrough)),
        nr_scraper::actions::Programs::default(),
    );
    let (page, captured) = tokio::join!(engine.fetch(ctx), endpoint.next());
    page.unwrap();
    captured.unwrap()
}

/// An endpoint answering `200 ok` to everything.
pub(super) async fn answering_ok() -> Endpoint {
    Endpoint::start(|_| Reply {
        headers: Vec::new(),
        body: b"ok".to_vec(),
    })
    .await
    .unwrap()
}

pub(super) fn url(endpoint: &Endpoint) -> String {
    format!("https://localhost:{}/", endpoint.port)
}
