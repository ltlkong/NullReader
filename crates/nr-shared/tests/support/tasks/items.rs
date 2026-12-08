use crate::model::Country;
use uuid::Uuid;

use super::*;
use crate::model::made_up_kinds::{heavy_a, light_a};
use crate::model::{CountryChoice, ScraperKind, SessionRef, SiteKeys};

pub(crate) fn spec(deadline_at_ms: u64) -> TaskSpec {
    TaskSpec {
        id: Uuid::from_u128(7),
        type_spec: crate::model::TaskTypeSpec::Scrape,
        parent: None,
        url: Some("https://a.example/p".into()),
        original_url: Some("https://a.example/p".into()),
        origin: Some("https://a.example".into()),
        formats: vec![crate::model::made_up_formats::TEXT_A.format],
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions: vec![],
        selectors: std::collections::BTreeMap::new(),
        deadline_at_ms,
        traffic_limit_bytes: crate::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: 0,
        reply_to: None,
        max_age_ms: 0,
    }
}

/// A step carrying the session `k`, as the planner plans it: carrying one, it captures none.
pub(crate) fn step(id: u16, kind: ScraperKind, timeout_ms: u64) -> Step {
    let session = SessionRef {
        storage_key: "k".into(),
        scraper: heavy_a(),
        created_at_ms: 1,
        expires_at_ms: 3_600_000,
        proven: false,
    };
    Step {
        sheets: false,
        id,
        capture_session: false,
        class: if kind == heavy_a() {
            crate::model::EngineClass::Heavy
        } else {
            crate::model::EngineClass::Light
        },
        late_after_ms: None,
        exit_late_after_ms: None,
        scraper: kind,
        proxy: None,
        route: crate::model::Route::Session(session),
        timeout_ms,
        offered_at_ms: 0,
        work: crate::producer::Assignment {
            own: vec![crate::model::made_up_formats::TEXT_A.format],
            conversions: Vec::new(),
        },
    }
}

/// Every route the planner sets.
pub(crate) fn plan() -> Plan {
    Plan {
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: Some("tpl_1".into()),
        },
        steps: vec![
            step(0, light_a(), 5_000),
            step(1, heavy_a(), 20_000),
            step(2, heavy_a(), 60_000),
        ],
        heard: Vec::new(),
        late: None,
        planned_at_ms: 0,
        notes: Vec::new(),
        site_actions: None,
    }
}

/// The routes the planner sets first: steps 0 and 1.
pub(crate) fn first_routes() -> Plan {
    let mut plan = plan();
    plan.steps.truncate(2);
    plan
}
