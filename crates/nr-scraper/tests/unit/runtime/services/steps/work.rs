use std::collections::BTreeMap;

use super::*;
use crate::interfaces::bundle::SessionState;

#[test]
fn a_capture_with_nothing_the_site_set_is_no_session() {
    let empty = crate::interfaces::bundle::sample::captured(SessionState::default());
    let f = nothing_to_keep(&empty).expect("nothing to keep");
    assert_eq!(f.reason, FailureReason::EmptyBody);
    let stored = crate::interfaces::bundle::sample::captured(SessionState {
        local_storage: BTreeMap::from([(
            "https://a.example".to_string(),
            BTreeMap::from([("k".to_string(), "v".to_string())]),
        )]),
        ..SessionState::default()
    });
    assert!(nothing_to_keep(&stored).is_none());
}

#[test]
fn a_session_is_kept_as_long_as_its_step_says_else_the_scrapers_own_time() {
    let job = |keep: serde_json::Value| -> ScrapeJob {
        serde_json::from_value(serde_json::json!({
            "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 1, "delivers": "session", "loads": "least",
            "url": "https://a.com/", "site": {"origin": "https://a.com", "template": null}, "proxy": null,
            "route": {"state": "new"}, "capture_session": true, "session_keep_ms": keep, "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
        }))
        .unwrap()
    };
    assert_eq!(keep_ms(&job(serde_json::json!(345_600_000))), 345_600_000);
    assert_eq!(
        keep_ms(&job(serde_json::Value::Null)),
        bundles::SESSION_KEEP_MS
    );
    assert_eq!(bundles::SESSION_KEEP_MS, 6 * 3_600_000);
}
