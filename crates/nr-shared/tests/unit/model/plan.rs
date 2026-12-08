use super::*;
use crate::model::Country;
use crate::model::{ExitPlace, GeoPoint, ProxyKind};

#[test]
fn stored_plan_keeps_proxy_id_and_kind_but_not_the_url() {
    let place = ExitPlace {
        country: Some(Country::from_static("DE")),
        timezone: Some("Europe/Berlin".into()),
        location: Some(GeoPoint {
            latitude: 52.52,
            longitude: 13.405,
        }),
    };
    let plan = Plan {
        site: SiteKeys {
            origin: "https://e.example".into(),
            template: None,
        },
        steps: vec![Step {
            sheets: false,
            id: 0,
            scraper: ScraperKind::parse("light-a").unwrap(),
            class: crate::model::EngineClass::Light,
            late_after_ms: None,
            exit_late_after_ms: None,
            proxy: Some(ProxyRef {
                id: "isp1".into(),
                kind: ProxyKind::Isp,
                sticky_ms: None,
                url: Some("http://user:secret@p.example:8080".into()),
                market: Some(Country::from_static("DE")),
                place: Some(place.clone()),
                group: Some("isp".into()),
                exit_ip: Some("198.51.100.4".into()),
                token: None,
            }),
            route: crate::model::Route::New,
            capture_session: false,
            timeout_ms: 1000,
            offered_at_ms: 5,
            work: Assignment::default(),
        }],
        heard: vec![0],
        late: None,
        planned_at_ms: 1,
        notes: Vec::new(),
        site_actions: None,
    };
    let stored = plan.without_proxy_urls();
    let json = serde_json::to_string(&stored).unwrap();
    assert!(
        !json.contains("secret") && !json.contains("p.example"),
        "{json}"
    );
    let proxy = stored.steps[0].proxy.as_ref().unwrap();
    assert_eq!((proxy.id.as_str(), proxy.kind), ("isp1", ProxyKind::Isp));
    assert_eq!(proxy.place.as_ref(), Some(&place), "no secret in it");
    assert_eq!(
        (stored.steps[0].offered_at_ms, stored.heard.as_slice()),
        (5, &[0][..]),
        "the rest of the plan stays"
    );
}

#[test]
fn a_plan_without_what_was_added_later_reads_as_none_heard() {
    let plan: Plan = serde_json::from_value(serde_json::json!({
        "site": {"origin": "https://e.example", "template": null},
        "steps": [{"id": 0, "kind": "light-a", "class": "light", "proxy": null, "route": {"state": "new"},
                   "capture_session": false, "timeout_ms": 1000,
                   "work": {"own": [], "conversions": []}}],
    }))
    .unwrap();
    assert_eq!(plan.steps[0].offered_at_ms, 0);
    assert!(plan.heard.is_empty() && plan.notes.is_empty());
    assert_eq!(plan.step(0).map(|s| s.id), Some(0));
    assert!(plan.step(1).is_none());
}

/// A route is written as its state, with what it carries beside it, and read back the same.
#[test]
fn a_route_is_written_as_its_state_with_what_it_carries() {
    let session = SessionRef {
        storage_key: "s/a".into(),
        scraper: crate::model::made_up_kinds::heavy_a(),
        created_at_ms: 100,
        expires_at_ms: 3_600_000,
        proven: false,
    };
    for (route, written, state) in [
        (
            Route::New,
            serde_json::json!({"state": "new"}),
            RouteState::New,
        ),
        (
            Route::Session(session.clone()),
            serde_json::json!({
                "state": "session", "storage_key": "s/a", "kind": "heavy-a",
                "created_at_ms": 100, "expires_at_ms": 3_600_000,
            }),
            RouteState::Session,
        ),
        (
            Route::Warm {
                instance: "heavy-a-1".into(),
            },
            serde_json::json!({"state": "warm", "instance": "heavy-a-1"}),
            RouteState::Warm,
        ),
    ] {
        assert_eq!(serde_json::to_value(&route).unwrap(), written);
        assert_eq!(serde_json::from_value::<Route>(written).unwrap(), route);
        assert_eq!(route.state(), state);
    }
    assert_eq!(Route::Session(session.clone()).session(), Some(&session));
    assert_eq!(session.age_at(1_100), 1_000);
}
