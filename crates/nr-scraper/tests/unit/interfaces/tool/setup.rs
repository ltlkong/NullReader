use crate::interfaces::EngineNotes;
use crate::interfaces::Traffic;
use std::time::Duration;

use crate::actions::PageError;
use bytes::Bytes;
use nr_shared::model::ScrapeJob;
use tokio::time::Instant;

use super::*;
use std::sync::Arc;

use crate::engine::heavy::BrowserPage;
use crate::engine::live::{DocumentResponse, LivePage, PageEvents};
use crate::engine::requests::RequestPolicy;
use crate::interfaces::bundle::{SessionBundle, SessionState};
use crate::interfaces::tool::Geolocation;

/// A page that fails the test when anything is done to it.
struct Untouchable;

#[async_trait]
impl LivePage for Untouchable {
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        unreachable!("events")
    }
    async fn add_world_script(&mut self, _: &str) -> Result<(), ScrapeError> {
        unreachable!("add_world_script")
    }
    async fn evaluate(&self, _: &str) -> Result<serde_json::Value, ScrapeError> {
        unreachable!("evaluate")
    }
    async fn html(&self, _: &str) -> Result<(Bytes, serde_json::Value), ScrapeError> {
        unreachable!("html")
    }
    async fn framed_html(
        &self,
        _: usize,
        _: tokio::time::Instant,
    ) -> Result<Option<Bytes>, ScrapeError> {
        unreachable!("framed_html")
    }
    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        unreachable!("url")
    }
    async fn documents(&self) -> u64 {
        unreachable!("documents")
    }
}

#[async_trait]
impl crate::actions::Page for Untouchable {
    fn pointer(&self) -> Option<(f64, f64)> {
        unreachable!("pointer")
    }
    async fn type_text(&self, _: &str) -> Result<(), PageError> {
        unreachable!("type_text")
    }
    async fn press(&self, _: &str) -> Result<(), PageError> {
        unreachable!("press")
    }
    async fn wheel(&self, _: f64, _: f64, _: f64, _: f64) -> Result<(), PageError> {
        unreachable!("wheel")
    }
    async fn pointer_move(&self, _: f64, _: f64) -> Result<(), PageError> {
        unreachable!("pointer_move")
    }
    async fn pointer_down(&self, _: f64, _: f64) -> Result<(), PageError> {
        unreachable!("pointer_down")
    }
    async fn pointer_up(&self, _: f64, _: f64) -> Result<(), PageError> {
        unreachable!("pointer_up")
    }
    async fn find(&self, _: &str, _: Instant) -> Result<crate::actions::Area, PageError> {
        unreachable!("find")
    }
    async fn screencast(
        &self,
    ) -> Result<tokio::sync::watch::Receiver<Option<crate::actions::ScreenFrame>>, PageError> {
        unreachable!("screencast")
    }
    async fn wait_for(&self, _: &str, _: Instant) -> Result<(), PageError> {
        unreachable!("wait_for")
    }
    async fn select_option(&self, _: &str, _: &str) -> Result<(), PageError> {
        unreachable!("select_option")
    }
    async fn reload(&mut self) -> Result<(), PageError> {
        unreachable!("reload")
    }
    fn reloaded(&self) -> bool {
        unreachable!("reloaded")
    }
    async fn document_set_cookies(&self) -> Result<bool, PageError> {
        unreachable!("document_set_cookies")
    }
    async fn posts(
        &self,
    ) -> Result<tokio::sync::watch::Receiver<crate::actions::Posts>, crate::actions::PageError>
    {
        unreachable!("posts")
    }
    async fn visit(&mut self, _: &str, _: tokio::time::Instant) -> Result<(), PageError> {
        unreachable!("visit")
    }
    async fn snapshot(&self, _: usize, _: Instant) -> Result<Bytes, PageError> {
        unreachable!("snapshot")
    }
    async fn read(&self, _: &str) -> Result<serde_json::Value, PageError> {
        unreachable!("read")
    }
}

#[async_trait]
impl NewPage for Untouchable {
    async fn set_timezone(&mut self, _: &str) -> Result<(), ScrapeError> {
        unreachable!("set_timezone")
    }
    async fn set_geolocation(&mut self, _: Geolocation) -> Result<(), ScrapeError> {
        unreachable!("set_geolocation")
    }
}

#[async_trait]
impl BrowserPage for Untouchable {
    fn generation(&self) -> u64 {
        unreachable!("generation")
    }
    fn hold(&mut self, _: nr_shared::machine::Place) {
        unreachable!("hold")
    }
    fn vacate(&mut self) {
        unreachable!("vacate")
    }
    async fn prepare(
        &mut self,
        _: Arc<dyn RequestPolicy>,
        _: crate::interfaces::Traffic,
        _: tokio::time::Instant,
    ) -> Result<(), ScrapeError> {
        unreachable!("prepare")
    }
    async fn apply_session(
        &mut self,
        _: &SessionBundle,
        _: nr_shared::time::Clock,
    ) -> Result<(), ScrapeError> {
        unreachable!("apply_session")
    }
    async fn goto(
        &mut self,
        _: &str,
        _: tokio::time::Instant,
    ) -> Result<cdp_pilot::Commit, ScrapeError> {
        unreachable!("goto")
    }
    fn watch_way(
        &self,
        _: &str,
        _: &crate::interfaces::EngineNotes,
    ) -> Option<crate::net::forward::WayWatch> {
        unreachable!("watch_way")
    }
    async fn response(&self) -> Result<Option<DocumentResponse>, ScrapeError> {
        unreachable!("response")
    }
    async fn output(
        &mut self,
        _: &nr_shared::model::Format,
        _: tokio::time::Instant,
    ) -> Result<Bytes, ScrapeError> {
        unreachable!("output")
    }
    async fn session_state(&mut self) -> Result<SessionState, ScrapeError> {
        unreachable!("session_state")
    }
    async fn accept_any_certificate(&mut self) -> Result<(), ScrapeError> {
        unreachable!("accept_any_certificate")
    }
    async fn idle(&mut self) -> bool {
        unreachable!("idle")
    }
    async fn close(self) {
        unreachable!("close")
    }
}

#[tokio::test]
async fn the_standard_setup_leaves_a_new_page_as_the_browser_made_it() {
    // A step through an exit whose place is known: still nothing is set.
    let job: ScrapeJob = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole",
        "url": "https://a.example/", "site": {"origin": "https://a.example", "template": null},
        "proxy": {"id": "isp1", "kind": "isp", "url": "http://p:1", "market": "CA",
                  "place": {"country": "CA", "timezone": "America/Vancouver",
                            "location": {"latitude": 49.17, "longitude": -123.13}}},
        "route": {"state": "new"}, "capture_session": false, "actions": [], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    let ctx = FetchContext {
        job,
        session: None,
        claimed_at_ms: 0,
        clock: nr_shared::time::Clock::simulated(0),
        files: Vec::new(),
        deadline: Instant::now() + Duration::from_secs(1),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    };
    NoSetup.set_up(&mut Untouchable, &ctx).await.unwrap();
}
