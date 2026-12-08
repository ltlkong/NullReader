use std::sync::Arc;

use nr_shared::model::{SiteKeys, Timings};
use nr_shared::time::Clock;
use nr_testing::tasks::MemoryTaskStore;

use super::*;
use nr_testing::kinds::light_a;

#[tokio::test(start_paused = true)]
async fn background_steps_finish_through_task_management() {
    let store = Arc::new(MemoryTaskStore::default());
    let clock = Clock::simulated(1_700_000_000_000);
    let reporter = Reporter::new(Tasks::new(store.clone(), clock));
    let record = StepRecord {
        notes: Vec::new(),
        task_id: nr_shared::model::TaskId::nil(),
        step_id: 0,
        scraper: light_a(),
        instance: String::new(),
        claimed_at_ms: 0,
        url: "https://a.example/".into(),
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: None,
        },
        proxy_id: Some("local".into()),
        site_token: None,
        state: nr_shared::model::RouteState::Session,
        identity: None,
        http_status: Some(200),
        verdict: None,
        failure: None,
        timings: Timings::default(),
        bytes: 10,
        traffic_bytes: 0,
        page_opened: false,
        passed_check: None,
        stopped_on: None,
        artifacts: Vec::new(),
        document: None,
        session_captured: None,
        capture_failure: None,
        answer: None,
        requests: None,
        not_made: Vec::new(),
        loops: Vec::new(),
        late: None,
        served_from: None,
    };
    let background = StepStart {
        background: true,
        ..StepStart::default()
    };
    let handled = reporter
        .step_finished(&record, &background, clock.now_ms() + 1_000)
        .await;
    assert_eq!(
        handled,
        Handled::Removed,
        "its report takes it out of its pool"
    );
    assert_eq!(store.inspect(|s| s.background.len()), 1);
}
