//! A page in memory for the module's tests and its units'.

#![allow(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]
#![allow(
    unreachable_pub,
    reason = "compiled here and as a public module of nr-testing, which other crates' tests use"
)]

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;
use bytes::Bytes;
use tokio::time::Instant;

use nr_scraper::actions::{Acts, Page, PageError};

/// A page's window: 800 by 600, on a page as high as its view unless told.
#[derive(Debug)]
pub struct Window {
    /// How far it is scrolled down.
    pub top: f64,
    /// The view's height.
    pub view: f64,
    /// The page's height.
    pub height: f64,
    /// The page stops the wheel (`overflow: hidden`).
    pub wheel_locked: bool,
    /// The page stops its script's scroll too.
    pub script_locked: bool,
    /// Where the last pointer event put the pointer.
    pub pointer: Option<(f64, f64)>,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            top: 0.0,
            view: 600.0,
            height: 600.0,
            wheel_locked: false,
            script_locked: false,
            pointer: None,
        }
    }
}

impl Window {
    fn scroll(&mut self, by: f64) {
        self.top = (self.top + by).clamp(0.0, (self.height - self.view).max(0.0));
    }

    fn stand(&self) -> serde_json::Value {
        serde_json::json!([self.top, 800.0, self.view, self.height])
    }
}

/// The page in memory (see the module).
#[derive(Debug, Default)]
pub struct FakePage {
    /// Each operation, as `verb arg`.
    pub calls: Mutex<Vec<String>>,
    /// Selectors an element matches.
    pub present: Mutex<HashSet<String>>,
    /// Selectors an element will match from a moment on.
    pub appears: HashMap<String, Instant>,
    /// Selectors an element matches until it was clicked this many times (a pager's next link on
    /// its last page).
    pub clicks_left: Mutex<HashMap<String, usize>>,
    /// The page's window, as the walk sees and scrolls it.
    pub window: Mutex<Window>,
    /// A `<select>`'s options: (value, text, lang).
    pub options: Vec<(String, String, String)>,
    /// Readings answered as told.
    pub answers: Vec<(&'static str, serde_json::Value)>,
    /// It was loaded again in its step.
    pub reloaded: bool,
    /// Its document's reply set cookies.
    pub set_cookies: bool,
    /// What its events tell of its document's posts, as they change.
    pub posts: Option<tokio::sync::watch::Receiver<nr_scraper::actions::Posts>>,
    /// Each element's box, by its selector; one present and not here is 100 by 40 about
    /// (400, 300).
    pub boxes: HashMap<String, nr_scraper::actions::Area>,
    /// Each input event (pointer, wheel, keys), as `verb arg`, at the (paused) time it was sent.
    pub input: Mutex<Vec<(Instant, String)>>,
    /// Every reading of the page not answered as told, finding an element and reading its
    /// document's reply fail so.
    pub fails: Option<PageError>,
}

impl FakePage {
    /// A page `height` pixels high.
    pub fn high(height: f64) -> Self {
        let page = Self::default();
        page.window.lock().unwrap().height = height;
        page
    }

    /// Where the window's top stands.
    pub fn top(&self) -> f64 {
        self.window.lock().unwrap().top
    }

    /// A page with an element for each selector of `present`.
    pub fn with(present: &[&str]) -> Self {
        let page = Self::default();
        page.present
            .lock()
            .unwrap()
            .extend(present.iter().map(std::string::ToString::to_string));
        page
    }

    /// Each operation asked of it so far, as `verb arg`.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn call(&self, call: String) {
        self.calls.lock().unwrap().push(call);
    }

    /// An input event, recorded as a call too.
    fn input(&self, event: String) {
        self.input
            .lock()
            .unwrap()
            .push((Instant::now(), event.clone()));
        self.call(event);
    }

    /// Each input event so far, at its time.
    pub fn inputs(&self) -> Vec<(Instant, String)> {
        self.input.lock().unwrap().clone()
    }

    /// A click's aim at `selector` (its box read, brought into view), recorded as `click
    /// selector`: the element's box, and the view's size; none when no element matches.
    fn aim(&self, selector: &str) -> serde_json::Value {
        if !self.has(selector) {
            return serde_json::Value::Null;
        }
        self.call(format!("click {selector}"));
        let mut left = self.clicks_left.lock().unwrap();
        if let Some(clicks) = left.get_mut(selector) {
            *clicks = clicks.saturating_sub(1);
            if *clicks == 0 {
                left.remove(selector);
                self.present.lock().unwrap().remove(selector);
            }
        }
        let area = self
            .boxes
            .get(selector)
            .copied()
            .unwrap_or(nr_scraper::actions::Area {
                x: 400.0,
                y: 300.0,
                width: 100.0,
                height: 40.0,
            });
        serde_json::json!([area.x, area.y, area.width, area.height, 800.0, 600.0])
    }

    fn has(&self, selector: &str) -> bool {
        self.present.lock().unwrap().contains(selector)
            || self
                .appears
                .get(selector)
                .is_some_and(|at| *at <= Instant::now())
    }

    fn found(&self, selector: &str) -> Result<(), PageError> {
        if let Some(err) = &self.fails {
            return Err(err.clone());
        }
        if self.has(selector) {
            Ok(())
        } else {
            Err(PageError::Misfit(format!(
                "no element matches {selector:?}"
            )))
        }
    }
}

#[async_trait]
impl Page for FakePage {
    async fn type_text(&self, text: &str) -> Result<(), PageError> {
        self.input(format!("type {text}"));
        Ok(())
    }

    async fn press(&self, key: &str) -> Result<(), PageError> {
        self.input(format!("press {key}"));
        Ok(())
    }

    /// Recorded as at the pointer when it is where the pointer was moved.
    async fn wheel(&self, x: f64, y: f64, dx: f64, dy: f64) -> Result<(), PageError> {
        let mut window = self.window.lock().unwrap();
        if window.pointer == Some((x, y)) {
            self.input(format!("wheel by {dx},{dy}"));
        } else {
            self.input(format!("wheel {x},{y} by {dx},{dy}"));
        }
        window.pointer = Some((x, y));
        if !window.wheel_locked {
            window.scroll(dy);
        }
        Ok(())
    }

    fn pointer(&self) -> Option<(f64, f64)> {
        self.window.lock().unwrap().pointer
    }

    async fn pointer_move(&self, x: f64, y: f64) -> Result<(), PageError> {
        self.window.lock().unwrap().pointer = Some((x, y));
        self.input(format!("move {x},{y}"));
        Ok(())
    }

    async fn pointer_down(&self, x: f64, y: f64) -> Result<(), PageError> {
        self.window.lock().unwrap().pointer = Some((x, y));
        self.input(format!("down {x},{y}"));
        Ok(())
    }

    async fn pointer_up(&self, x: f64, y: f64) -> Result<(), PageError> {
        self.window.lock().unwrap().pointer = Some((x, y));
        self.input(format!("up {x},{y}"));
        Ok(())
    }

    async fn find(
        &self,
        selector: &str,
        _: Instant,
    ) -> Result<nr_scraper::actions::Area, PageError> {
        Err(PageError::Misfit(format!("{selector:?} is not drawn")))
    }

    async fn screencast(
        &self,
    ) -> Result<tokio::sync::watch::Receiver<Option<nr_scraper::actions::ScreenFrame>>, PageError>
    {
        Err(PageError::Tool("no frames".into()))
    }

    async fn wait_for(&self, selector: &str, until: Instant) -> Result<(), PageError> {
        if !self.has(selector) {
            match self.appears.get(selector) {
                Some(at) if *at <= until => tokio::time::sleep_until(*at).await,
                _ => {
                    tokio::time::sleep_until(until).await;
                    return Err(PageError::Misfit(format!("{selector:?} did not appear")));
                }
            }
        }
        self.call(format!("wait_for {selector}"));
        Ok(())
    }

    /// As the adaptor's: only an option whose value is `value`.
    async fn select_option(&self, selector: &str, value: &str) -> Result<(), PageError> {
        self.found(selector)?;
        if !self.options.iter().any(|(v, _, _)| v == value) {
            return Err(PageError::Misfit(format!(
                "{selector:?} is no select with an option of value {value:?}"
            )));
        }
        self.call(format!("select {selector}={value}"));
        Ok(())
    }

    async fn reload(&mut self) -> Result<(), PageError> {
        self.call("reload".into());
        self.reloaded = true;
        Ok(())
    }

    fn reloaded(&self) -> bool {
        self.reloaded
    }

    async fn document_set_cookies(&self) -> Result<bool, PageError> {
        self.fails.clone().map_or(Ok(self.set_cookies), Err)
    }

    async fn posts(
        &self,
    ) -> Result<tokio::sync::watch::Receiver<nr_scraper::actions::Posts>, PageError> {
        self.posts
            .clone()
            .ok_or_else(|| PageError::Tool("the page does not follow its posts".into()))
    }

    async fn visit(&mut self, url: &str, _: Instant) -> Result<(), PageError> {
        self.call(format!("visit {url}"));
        Ok(())
    }

    async fn read(&self, expression: &str) -> Result<serde_json::Value, PageError> {
        use serde_json::json;
        if let Some((key, value)) = self
            .answers
            .iter()
            .find(|(key, _)| expression.contains(key))
        {
            self.call(format!("read {key}"));
            return Ok(value.clone());
        }
        if let Some(err) = &self.fails {
            return Err(err.clone());
        }
        if expression.contains("scrollIntoViewIfNeeded") {
            let at = expression.find("querySelector(").unwrap() + "querySelector(".len();
            let mut literal = serde_json::Deserializer::from_str(&expression[at..]).into_iter();
            let selector: String = literal.next().unwrap().unwrap();
            return Ok(self.aim(&selector));
        }
        if expression == "[innerWidth, innerHeight]" {
            return Ok(json!([800.0, 600.0]));
        }
        if let Some(at) = expression.find("].map((s) => { if (s === null) return 1;") {
            // Whether each selector matches; one ending in `[` is no selector to the page.
            let list: Vec<Option<String>> = serde_json::from_str(&expression[..=at]).unwrap();
            let each: Vec<serde_json::Value> = list
                .iter()
                .map(|s| match s.as_deref() {
                    None => json!(1),
                    Some(s) if s.ends_with('[') => json!(format!("'{s}' is not a valid selector")),
                    Some(s) => json!(i64::from(self.has(s))),
                })
                .collect();
            return Ok(json!(each));
        }
        if expression.contains("[...e.options]") {
            return Ok(json!(self.options));
        }
        // The walk's scripts: the page's script scrolling, arming the wait for a scroll's rest, the
        // window at rest.
        let mut window = self.window.lock().unwrap();
        if let Some(at) = expression.find("scrollBy({ top: ") {
            let by = &expression[at + "scrollBy({ top: ".len()..];
            let by: f64 = by[..by.find(',').unwrap()].parse().unwrap();
            self.call(format!("script scroll by {by}"));
            if !window.script_locked {
                window.scroll(by);
            }
            return Ok(window.stand());
        }
        if expression.contains("__nrRest = ") {
            return Ok(json!(true));
        }
        if expression.contains("__nrRest()") || expression.contains("scrollHeight") {
            return Ok(window.stand());
        }
        Ok(json!(true))
    }

    /// The page as it stands: the elements present now, by their selectors in order, each a
    /// paragraph.
    async fn snapshot(&self, most: usize, _until: Instant) -> Result<Bytes, PageError> {
        if let Some(err) = &self.fails {
            return Err(err.clone());
        }
        self.call(format!("snapshot within {most}"));
        let mut present: Vec<String> = self.present.lock().unwrap().iter().cloned().collect();
        present.sort();
        let mut html = String::from("<body>");
        for p in &present {
            html.push_str("<p>");
            html.push_str(p);
            html.push_str("</p>");
        }
        html.push_str("</body>");
        Ok(Bytes::from(html))
    }
}

/// What the module sees of a [`FakePage`].
#[derive(Debug, Default)]
pub struct FakeSight {
    /// Loaders the view shows that were not brought back.
    pub in_view: u64,
    /// Loaders reaching below the view with content lower.
    pub below: Option<nr_scraper::actions::Below>,
    /// The top of the highest loader wholly above the view.
    pub above: Option<f64>,
    /// Pieces of content new at each sighting.
    pub new_content: u64,
    /// Requests of the page's activity on their way.
    pub requests_open: u64,
    /// When the page comes to rest; `None`: it stays active.
    pub rests_at: Option<Instant>,
    /// How many times it was sighted.
    pub sightings: usize,
    /// How many times loaders were brought back.
    pub brought_back: usize,
    /// How many times the page's rest was waited for.
    pub rests: usize,
    /// When the check the page shows is past its bound; none: never.
    pub check_over_at: Option<Instant>,
}

impl FakeSight {
    /// A sight of a page that comes to rest at `at`.
    pub fn resting_at(at: Instant) -> Self {
        Self {
            rests_at: Some(at),
            ..Self::default()
        }
    }
}

#[async_trait]
impl nr_scraper::actions::Sight for FakeSight {
    async fn sight(&mut self, page: &dyn Page) -> Result<nr_scraper::actions::Sighting, PageError> {
        self.sightings += 1;
        let stand = page.read("scrollHeight").await?;
        let stand = |at: usize| stand[at].as_f64().unwrap();
        Ok(nr_scraper::actions::Sighting {
            top: stand(0),
            width: stand(1),
            view: stand(2),
            height: stand(3),
            in_view: self.in_view,
            below: self.below,
            above: self.above,
            new_content: self.new_content,
            requests_open: self.requests_open,
        })
    }

    async fn brought_back(&mut self, _: &dyn Page) -> Result<(), PageError> {
        self.brought_back += 1;
        self.in_view = 0;
        Ok(())
    }

    async fn check_over(&mut self) {
        match self.check_over_at {
            Some(at) => tokio::time::sleep_until(at).await,
            None => std::future::pending().await,
        }
    }

    async fn rest(&mut self, _: &dyn Page, until: Instant) -> Result<bool, PageError> {
        self.rests += 1;
        match self.rests_at {
            Some(at) if at <= until => {
                tokio::time::sleep_until(at).await;
                Ok(true)
            }
            _ => {
                tokio::time::sleep_until(until).await;
                Ok(false)
            }
        }
    }
}

/// The acts of a step's own actions, counted as each begins.
#[derive(Debug, Default)]
pub struct CountedActs(AtomicU64);

impl CountedActs {
    /// How many began so far.
    pub fn began(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Acts for CountedActs {
    fn begin(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}
