//! What the standard heavy engine waits for, by step kind, on a fake
//! browser whose pages live a scripted life (their events, their probe's
//! readings, their document) on simulated time; and how it measures its
//! browser, with a fake whose pages load the capture endpoint through a real
//! HTTPS client (local I/O only, nothing waits on a clock: the client runs
//! on a runtime of its own, from a blocking task, so that simulated time
//! stands still while its I/O is in flight).

#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use crate::interfaces::EngineNotes;
use crate::interfaces::Traffic;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use strum::VariantArray as _;

use crate::actions::PageError;
use async_trait::async_trait;
use bytes::Bytes;
use http::HeaderMap;
use nr_shared::model::{
    Delivers, Format, FormatSpec, Loads, LoopRun, Means, Route, RouteState, ScrapeJob, ServedFrom,
    SessionRef, Verb,
};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use super::*;
use crate::engine::equipped::Equipped;
use crate::engine::live::{LivePage, PageEvent, PageEvents};
use crate::engine::ready;
use crate::engine::ready::probe_script;
use crate::engine::requests::{Asked, Decision, Refused, RequestPolicy};
use crate::interfaces::bundle::SessionState;
use crate::interfaces::bundle::{BrowserReport, SessionBundle};
use crate::interfaces::tool::{Geolocation, NewPage};
use crate::judge::RequestKind;
use crate::judge::{Ended, Judge};

const ARTICLE: &str = "<html><head><title>An article</title></head><body><main><h1>An article</h1>";

fn article() -> String {
    let para = "<p>".to_string()
        + &"Lorem ipsum dolor sit amet consectetur adipiscing. ".repeat(12)
        + "</p>";
    format!("{ARTICLE}{}</main></body></html>", para.repeat(6))
}

/// A page that only a browser that passes the check gets through.
fn challenge() -> String {
    "<html><head><title>Just a moment</title></head><body>\
     <script>window._cf_chl_opt={cType:'managed'}</script></body></html>"
        .to_string()
}

/// What happens to a page at a moment of its life.
#[derive(Clone)]
enum Step {
    Event(PageEvent),
    /// The probe's reading: pieces of content seen, the main thread
    /// unidled since work, characters shown, loaders in view the walk
    /// brought back.
    Read {
        pieces: u64,
        unidled: bool,
        content: u64,
        brought_back: u64,
    },
    Html(String),
    /// Its document with the frames it shows read into it, from now on.
    Framed(String),
    /// What the browser drew of the page from now on.
    Drawing(serde_json::Value),
    /// The page goes to another document as this of it is read next.
    Moves(Read, Moves),
    /// Where its loaders stand from now on, as the probe tells the walk.
    Loaders(Loaders),
    /// The page grows this high.
    Grows(f64),
    /// The probe's sight of the page is never answered from now on.
    Unseen,
}

/// Where a fake page's loaders stand, as its probe tells the walk: in the
/// view and not brought back; reaching below it (the highest one's top,
/// the lowest one's bottom); wholly above it (the highest one's top).
#[derive(Clone, Copy, Default)]
struct Loaders {
    in_view: u64,
    below: Option<(f64, f64)>,
    above: Option<f64>,
}

/// A page's life after it is sent somewhere, by milliseconds since.
#[derive(Clone)]
struct Life(Vec<(u64, Step)>);

fn commit(url: &str) -> Step {
    Step::Event(PageEvent::Committed {
        url: url.to_string(),
        error_page: false,
    })
}

/// The page sets off to another document (each commit after its first
/// follows one, as a browser tells it).
fn sets_off() -> Step {
    Step::Event(PageEvent::NavigationStarted)
}

fn parsed() -> Step {
    Step::Event(PageEvent::DomContentLoaded)
}

fn loaded() -> Step {
    Step::Event(PageEvent::Loaded)
}

fn rest(pieces: u64) -> Step {
    Step::Read {
        pieces,
        unidled: false,
        content: 200,
        brought_back: 0,
    }
}

fn sent(id: &str, url: &str, kind: RequestKind) -> Step {
    Step::Event(PageEvent::RequestSent {
        id: id.to_string(),
        url: url.to_string(),
        kind,
        headers: HeaderMap::new(),
        document: Some("https://a.example/".to_string()),
        listing: crate::judge::Listing::Clear,
    })
}

fn ended(id: &str) -> Step {
    Step::Event(PageEvent::RequestEnded {
        id: id.to_string(),
        ended: Ended::answered(200),
    })
}

/// A request ended with `status` and `headers`, its body not told.
fn replied(id: &str, status: u16, headers: &[(&'static str, &'static str)]) -> Step {
    Step::Event(PageEvent::RequestEnded {
        id: id.to_string(),
        ended: Ended {
            headers: header_map(headers),
            ..Ended::answered(status)
        },
    })
}

fn header_map(headers: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in headers {
        map.insert(*name, value.parse().unwrap());
    }
    map
}

/// The bodies a browser's pages hold of replies, by request, and the
/// requests whose body they were asked for.
#[derive(Default)]
struct Bodies {
    held: std::collections::HashMap<&'static str, &'static str>,
    asked: Mutex<Vec<String>>,
}

impl Life {
    /// Committed, parsed, read and loaded at once, and read again with
    /// nothing new a moment later (two readings at one moment are one: the
    /// first's new content would hold the page).
    fn whole() -> Self {
        Life(vec![
            (0, Step::Html(article())),
            (0, commit("https://a.example/")),
            (0, parsed()),
            (0, rest(40)),
            (0, loaded()),
            (1, rest(40)),
        ])
    }
}

/// What a fake page shows and has read, and who listens.
#[derive(Default)]
struct Shown {
    html: String,
    /// Its document with the frames it shows read into it; none: it holds
    /// no frame.
    framed: Option<String>,
    /// What the probe says the browser drew of it.
    drawing: serde_json::Value,
    /// Where the page was sent last: its document's response.
    url: Option<String>,
    listeners: Vec<mpsc::UnboundedSender<PageEvent>>,
    /// Documents the page committed: told to its listeners as counted.
    documents: u64,
    /// What the page does as it is read next (`Step::Moves`).
    moves: Option<(Read, Moves)>,
    /// How far its window is scrolled, and how high its document is (its
    /// view is 600 high): each document is shown from its top.
    top: f64,
    height: f64,
    loaders: Loaders,
    /// Its probe's sight is never answered (`Step::Unseen`).
    unseen: bool,
}

/// What of a page is read.
#[derive(Clone, Copy, PartialEq)]
enum Read {
    Document,
    /// Its document with its frames.
    Frames,
    Picture,
}

/// How a page goes to another document as it is read.
#[derive(Clone)]
enum Moves {
    /// The read fails as one whose document went away under it, before
    /// the commit of the document the page goes to is told (by its life).
    Failing,
    /// The read answers with the document it was sent to, the page having
    /// committed another before the answer: at this address, showing this
    /// (and no frame).
    Answering(&'static str, String),
}

impl Shown {
    /// `event` happened: told to every listener, a commit counted.
    fn tell(&mut self, event: &PageEvent) {
        if matches!(event, PageEvent::Committed { .. }) {
            self.documents += 1;
            self.top = 0.0;
        }
        for listener in &self.listeners {
            let _ = listener.send(event.clone());
        }
    }

    /// `read` of the page is read: it goes to another document as it was
    /// told to.
    fn read(&mut self, read: Read) -> Result<(), ScrapeError> {
        let moves = match self.moves.take() {
            Some((of, moves)) if of == read => moves,
            other => {
                self.moves = other;
                return Ok(());
            }
        };
        match moves {
            Moves::Failing => Err(ScrapeError::Moved("read: gone".into())),
            Moves::Answering(url, html) => {
                self.tell(&PageEvent::NavigationStarted);
                self.tell(&PageEvent::Committed {
                    url: url.to_string(),
                    error_page: false,
                });
                self.html = html;
                self.framed = None;
                Ok(())
            }
        }
    }
}

/// Counts the operations the actions module asks of its pages. A measurable one's pages
/// can be told to accept any certificate, and then load what they are sent
/// to with an HTTPS client.
struct FakeBrowser {
    actions: Arc<AtomicUsize>,
    generation: Arc<AtomicU64>,
    measurable: Arc<AtomicBool>,
    /// Pages told to accept any certificate (measurements).
    trusting: Arc<AtomicUsize>,
    life: Life,
    /// Pages idled to be parked.
    idled: Arc<AtomicUsize>,
    /// It makes a picture of a page (`nr_testing::formats::PICTURE`); how many
    /// it made.
    pictures: Option<Arc<AtomicUsize>>,
    /// Its parked pages fail to be prepared for a new step once set.
    stale: Arc<std::sync::atomic::AtomicBool>,
    /// What the session's localStorage script records in its pages.
    storage_report: Option<serde_json::Value>,
    /// What each page opened or prepared was told to leave out, in turn.
    left_out: Arc<Mutex<Vec<Vec<RequestKind>>>>,
    /// The status its pages' documents are replied with.
    status: u16,
    /// The type its pages' documents are replied with; none named.
    content_type: Option<&'static str>,
    bodies: Arc<Bodies>,
    /// How high its pages' documents are.
    height: f64,
    /// What was done to the window of its pages, and where it stood when a
    /// picture was made or a unit acted.
    scrolls: Arc<Mutex<Vec<String>>>,
    /// The world scripts put into its pages but the probe and the
    /// session's localStorage, and where they were sent, in turn.
    set_up: Arc<Mutex<Vec<String>>>,
    /// The size each read of a page's document with its frames was to
    /// stay within, in turn.
    frames_read: Arc<Mutex<Vec<usize>>>,
    /// The life its pages live from each click on (none: a click does nothing to the page).
    clicked: Option<Life>,
    /// Each click and press on its pages, with the documents the page had committed then.
    acted_on: Arc<Mutex<Vec<String>>>,
    /// Each move of the pointer on its pages: the documents the page had
    /// committed then.
    moves: Arc<Mutex<Vec<u64>>>,
    /// Its pages' navigations end as a download's does: given up by the browser
    /// (`net::ERR_ABORTED`) once its reply was recorded.
    downloads: bool,
}

impl Default for FakeBrowser {
    fn default() -> Self {
        Self {
            actions: Arc::default(),
            generation: Arc::new(AtomicU64::new(1)),
            measurable: Arc::default(),
            trusting: Arc::default(),
            life: Life::whole(),
            idled: Arc::default(),
            pictures: None,
            stale: Arc::default(),
            storage_report: None,
            left_out: Arc::default(),
            status: 200,
            content_type: None,
            bodies: Arc::default(),
            height: 600.0,
            scrolls: Arc::default(),
            set_up: Arc::default(),
            frames_read: Arc::default(),
            clicked: None,
            acted_on: Arc::default(),
            moves: Arc::default(),
            downloads: false,
        }
    }
}

/// Every kind of request, in one order.
const KINDS: [RequestKind; 13] = [
    RequestKind::Document,
    RequestKind::Script,
    RequestKind::Style,
    RequestKind::Image,
    RequestKind::Media,
    RequestKind::Font,
    RequestKind::TextTrack,
    RequestKind::Manifest,
    RequestKind::Prefetch,
    RequestKind::Data,
    RequestKind::Socket,
    RequestKind::Ping,
    RequestKind::Other,
];

/// The kinds a page's policy leaves out, in [`KINDS`]' order.
async fn unread(policy: &dyn RequestPolicy) -> Vec<RequestKind> {
    let mut unread = Vec::new();
    let headers = HeaderMap::new();
    for kind in KINDS {
        let asked = Asked {
            id: None,
            method: "GET",
            url: "https://a.example/x",
            kind,
            main_frame: false,
            headers: &headers,
            body: None,
            context: "c",
        };
        if policy.decide(asked, None, None).await == Decision::Refuse(Refused::Unread) {
            unread.push(kind);
        }
    }
    unread
}

struct FakePage {
    actions: Arc<AtomicUsize>,
    generation: u64,
    measurable: Arc<AtomicBool>,
    trusting: Arc<AtomicUsize>,
    client: Option<reqwest::Client>,
    cookie: Option<String>,
    life: Life,
    shown: Arc<Mutex<Shown>>,
    /// The probe's reading and its version.
    readings: watch::Sender<(i64, serde_json::Value)>,
    idled: Arc<AtomicUsize>,
    pictures: Option<Arc<AtomicUsize>>,
    living: Option<crate::interfaces::helpers::AbortOnDrop<()>>,
    stale: Arc<std::sync::atomic::AtomicBool>,
    storage_report: Option<serde_json::Value>,
    /// The session's localStorage script was planted.
    planted: bool,
    left_out: Arc<Mutex<Vec<Vec<RequestKind>>>>,
    status: u16,
    content_type: Option<&'static str>,
    bodies: Arc<Bodies>,
    scrolls: Arc<Mutex<Vec<String>>>,
    set_up: Arc<Mutex<Vec<String>>>,
    frames_read: Arc<Mutex<Vec<usize>>>,
    clicked: Option<Life>,
    /// The life it lives since its last click.
    clicked_living: Mutex<Option<crate::interfaces::helpers::AbortOnDrop<()>>>,
    acted_on: Arc<Mutex<Vec<String>>>,
    moves: Arc<Mutex<Vec<u64>>>,
    downloads: bool,
    /// A key, a click or typed text was given since its probe last read it at an idle moment: the
    /// page's work, which that reading follows.
    input: AtomicBool,
    /// Its place among the open pages: it has no context, so it gives it back as it is dropped.
    place: Option<nr_shared::machine::Place>,
}

#[async_trait]
impl Browser for FakeBrowser {
    type Page = FakePage;
    fn outputs(&self) -> Vec<FormatSpec> {
        self.pictures
            .iter()
            .map(|_| nr_testing::formats::PICTURE)
            .collect()
    }
    async fn connect(&self) -> Result<u64, ScrapeError> {
        Ok(self.generation.load(Ordering::SeqCst))
    }
    async fn open(
        &self,
        _: &FetchContext,
        policy: Arc<dyn RequestPolicy>,
        place: Option<nr_shared::machine::Place>,
    ) -> Result<FakePage, ScrapeError> {
        let unread = unread(&*policy).await;
        self.left_out.lock().unwrap().push(unread);
        Ok(FakePage {
            actions: self.actions.clone(),
            generation: self.generation.load(Ordering::SeqCst),
            measurable: self.measurable.clone(),
            trusting: self.trusting.clone(),
            client: None,
            cookie: None,
            life: self.life.clone(),
            shown: Arc::new(Mutex::new(Shown {
                height: self.height,
                ..Shown::default()
            })),
            readings: watch::channel((0, serde_json::Value::Null)).0,
            idled: self.idled.clone(),
            pictures: self.pictures.clone(),
            living: None,
            stale: self.stale.clone(),
            storage_report: self.storage_report.clone(),
            planted: false,
            left_out: self.left_out.clone(),
            status: self.status,
            content_type: self.content_type,
            bodies: self.bodies.clone(),
            scrolls: self.scrolls.clone(),
            set_up: self.set_up.clone(),
            frames_read: self.frames_read.clone(),
            clicked: self.clicked.clone(),
            clicked_living: Mutex::default(),
            acted_on: self.acted_on.clone(),
            moves: self.moves.clone(),
            downloads: self.downloads,
            input: AtomicBool::new(false),
            place,
        })
    }
    fn acts(&self) -> &'static [Verb] {
        Verb::VARIANTS
    }
    async fn close(&self) {}
}

impl FakePage {
    #[expect(
        clippy::unnecessary_wraps,
        reason = "what each of the fake page's actions gives"
    )]
    fn acted(&self) -> Result<(), PageError> {
        self.actions.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    /// The window scrolled by `by`, as `how`.
    fn scroll(&self, how: &str, by: f64) {
        let mut shown = self.shown.lock().unwrap();
        shown.top = (shown.top + by).clamp(0.0, (shown.height - 600.0).max(0.0));
        let way = if by < 0.0 { "up" } else { "down" };
        let top = shown.top;
        self.scrolls
            .lock()
            .unwrap()
            .push(format!("{how} {way} to {top}"));
    }

    /// Live the page's life from now, in a task of its own.
    fn live(&mut self) {
        self.living = Some(self.lives(self.life.clone()));
    }

    /// `action` was done on the page: noted with the documents it had committed.
    fn acted_on(&self, action: &str) {
        let documents = self.shown.lock().unwrap().documents;
        self.acted_on
            .lock()
            .unwrap()
            .push(format!("{action} on {documents}"));
    }

    /// `life` lived from now, in a task of its own.
    fn lives(&self, life: Life) -> crate::interfaces::helpers::AbortOnDrop<()> {
        let (shown, readings) = (self.shown.clone(), self.readings.clone());
        let scrolls = self.scrolls.clone();
        let started = Instant::now();
        crate::interfaces::helpers::AbortOnDrop(tokio::spawn(async move {
            for (at, step) in life.0 {
                tokio::time::sleep_until(started + Duration::from_millis(at)).await;
                befalls(step, &shown, &readings, &scrolls);
            }
        }))
    }
}

/// `step` befalls the page that shows `shown`, its probe reading `readings`, its window going as
/// `scrolls` says.
fn befalls(
    step: Step,
    shown: &Mutex<Shown>,
    readings: &watch::Sender<(i64, serde_json::Value)>,
    scrolls: &Mutex<Vec<String>>,
) {
    match step {
        Step::Event(event) => shown.lock().unwrap().tell(&event),
        Step::Html(html) => shown.lock().unwrap().html = html,
        Step::Framed(framed) => shown.lock().unwrap().framed = Some(framed),
        Step::Drawing(drawing) => shown.lock().unwrap().drawing = drawing,
        Step::Moves(read, moves) => shown.lock().unwrap().moves = Some((read, moves)),
        Step::Loaders(loaders) => shown.lock().unwrap().loaders = loaders,
        Step::Grows(height) => {
            shown.lock().unwrap().height = height;
            scrolls.lock().unwrap().push(format!("grew to {height}"));
        }
        Step::Unseen => shown.lock().unwrap().unseen = true,
        Step::Read {
            pieces,
            unidled,
            content,
            brought_back,
        } => readings.send_modify(|(version, reading)| {
            *version += 1;
            *reading = serde_json::json!({
                "version": *version, "dom": *version, "loaded": true,
                "unidled": unidled, "busy_ms": 0, "since_work_ms": 5000,
                "pieces": pieces, "shown": content, "content": content, "brought_back": brought_back,
                "loaders_shown": brought_back
            });
        }),
    }
}

#[async_trait]
impl LivePage for FakePage {
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        let (tell, mut events) = mpsc::unbounded_channel();
        self.shown.lock().unwrap().listeners.push(tell);
        Ok(Box::pin(futures::stream::poll_fn(move |cx| {
            events.poll_recv(cx)
        })))
    }
    async fn add_world_script(&mut self, source: &str) -> Result<(), ScrapeError> {
        if source.contains("__nrLocalStorage") {
            self.planted = true;
        } else if source
            != probe_script(
                &crate::judge::judges::base().probe(),
                crate::judge::Runs::Browser,
                true,
            )
        {
            self.set_up.lock().unwrap().push(format!("script {source}"));
        }
        Ok(())
    }
    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError> {
        // Answered after a round trip, as a browser answers: what the page told meanwhile is heard
        // first.
        tokio::task::yield_now().await;
        if expression.contains("__nrLocalStorage") {
            let unplanted = serde_json::json!(["https://a.example", null]);
            return Ok(match (&self.storage_report, self.planted) {
                (Some(report), true) => report.clone(),
                _ => unplanted,
            });
        }
        // The probe's sight, for the walk, and the loaders brought back.
        if expression.contains("__nrProbe.sight()") {
            if self.shown.lock().unwrap().unseen {
                return std::future::pending().await;
            }
            let shown = self.shown.lock().unwrap();
            let Loaders {
                in_view,
                below,
                above,
            } = shown.loaders;
            let below = below.map_or(serde_json::json!([0, 0, 0]), |(top, bottom)| {
                serde_json::json!([1, top, bottom])
            });
            return Ok(serde_json::json!({
                "top": shown.top, "width": 800.0, "view": 600.0, "height": shown.height,
                "in_view": in_view, "below": below, "above_top": above, "pieces": 40
            }));
        }
        // The loaders in the view are brought back: a reading is due, which
        // counts them.
        if expression.contains("__nrProbe.broughtBack()") {
            let back = std::mem::take(&mut self.shown.lock().unwrap().loaders.in_view);
            self.readings.send_modify(|(version, reading)| {
                *version += 1;
                reading["version"] = (*version).into();
                reading["brought_back"] = back.into();
            });
            self.scrolls.lock().unwrap().push("brought back".into());
            return Ok(serde_json::json!(true));
        }
        let asked = expression
            .split("next(")
            .nth(1)
            .and_then(|rest| rest.split(')').next())
            .expect("the probe is asked for its next reading");
        let (after, idle) = asked.split_once(", ").expect("a version and whether idle");
        let mut after: i64 = after.parse().unwrap();
        let mut readings = self.readings.subscribe();
        if idle == "true" {
            // Its next reading is the one after the page's next work: an input given since its
            // last, handled, has it read as it stands.
            if self.input.swap(false, Ordering::SeqCst) {
                return Ok(readings.borrow().1.clone());
            }
            after = after.max(readings.borrow().0);
        }
        let (_, reading) = readings
            .wait_for(|(version, _)| *version > after)
            .await
            .expect("the page lives")
            .clone();
        Ok(reading)
    }
    async fn reply_body(&self, id: &str) -> Result<Bytes, ScrapeError> {
        self.bodies.asked.lock().unwrap().push(id.to_string());
        match self.bodies.held.get(id) {
            Some(body) => Ok(Bytes::from_static(body.as_bytes())),
            None => Err(ScrapeError::engine("reply body", "not held")),
        }
    }
    async fn html(&self, with: &str) -> Result<(Bytes, serde_json::Value), ScrapeError> {
        assert_eq!(with, "globalThis.__nrProbe ? __nrProbe.drawing() : null");
        let mut shown = self.shown.lock().unwrap();
        let read = (Bytes::from(shown.html.clone()), shown.drawing.clone());
        shown.read(Read::Document)?;
        Ok(read)
    }
    async fn framed_html(&self, most: usize, _: Instant) -> Result<Option<Bytes>, ScrapeError> {
        self.frames_read.lock().unwrap().push(most);
        let mut shown = self.shown.lock().unwrap();
        let read = shown.framed.clone().map(Bytes::from);
        shown.read(Read::Frames)?;
        Ok(read)
    }
    async fn documents(&self) -> u64 {
        self.shown.lock().unwrap().documents
    }
    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        Ok(self.shown.lock().unwrap().url.clone())
    }
}

/// Each operation is counted, but a move of the pointer, which is noted
/// apart ([`FakeBrowser::moves`]); none does anything to the page.
#[async_trait]
impl crate::actions::Page for FakePage {
    fn pointer(&self) -> Option<(f64, f64)> {
        None
    }
    async fn type_text(&self, _: &str) -> Result<(), PageError> {
        self.input.store(true, Ordering::SeqCst);
        self.acted()
    }
    async fn press(&self, _: &str) -> Result<(), PageError> {
        self.acted_on("press");
        self.input.store(true, Ordering::SeqCst);
        self.acted()
    }
    async fn wheel(&self, _: f64, _: f64, _: f64, dy: f64) -> Result<(), PageError> {
        self.scroll("wheel", dy);
        self.acted()
    }
    async fn pointer_move(&self, _: f64, _: f64) -> Result<(), PageError> {
        let documents = self.shown.lock().unwrap().documents;
        self.moves.lock().unwrap().push(documents);
        Ok(())
    }
    async fn pointer_down(&self, _: f64, _: f64) -> Result<(), PageError> {
        Ok(())
    }
    /// A click's release.
    async fn pointer_up(&self, _: f64, _: f64) -> Result<(), PageError> {
        self.acted_on("click");
        if let Some(Life(life)) = &self.clicked {
            // What the click sets off at once the browser tells before it answers the click.
            let (now, later): (Vec<_>, Vec<_>) = life.iter().cloned().partition(|(at, _)| *at == 0);
            for (_, step) in now {
                befalls(step, &self.shown, &self.readings, &self.scrolls);
            }
            *self.clicked_living.lock().unwrap() = Some(self.lives(Life(later)));
        }
        self.input.store(true, Ordering::SeqCst);
        self.acted()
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
        self.acted()
    }
    async fn select_option(&self, _: &str, _: &str) -> Result<(), PageError> {
        self.acted()
    }
    async fn reload(&mut self) -> Result<(), PageError> {
        self.acted()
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
        self.acted()
    }
    async fn snapshot(&self, _: usize, _: Instant) -> Result<Bytes, PageError> {
        unreachable!("snapshot")
    }
    /// Only the walk's scripts (`crate::actions::Walk`): the page's script
    /// scrolling, the wait for a scroll's rest armed, where the window
    /// stands; the probe, which the walk's sight asks through it, as
    /// the page evaluates it; a click's aim (a box in the middle); and the
    /// view's size, 800 by 600.
    async fn read(&self, expression: &str) -> Result<serde_json::Value, PageError> {
        if expression.contains("scrollIntoViewIfNeeded") {
            return Ok(serde_json::json!([400.0, 300.0, 100.0, 40.0, 800.0, 600.0]));
        }
        if expression == "[innerWidth, innerHeight]" {
            return Ok(serde_json::json!([800.0, 600.0]));
        }
        if expression.contains("__nrProbe") {
            return LivePage::evaluate(self, expression)
                .await
                .map_err(|e| PageError::Tool(e.to_string()));
        }
        if let Some(at) = expression.find("scrollBy({ top: ") {
            let by = &expression[at + "scrollBy({ top: ".len()..];
            self.scroll("script", by[..by.find(',').unwrap()].parse().unwrap());
        } else if expression.contains("__nrRest = ") {
            return Ok(serde_json::json!(true));
        } else if !expression.contains("scrollHeight") && !expression.contains("__nrRest()") {
            return Err(PageError::Tool("the fake reads nothing else".into()));
        }
        let shown = self.shown.lock().unwrap();
        Ok(serde_json::json!([shown.top, 800.0, 600.0, shown.height]))
    }
}

#[async_trait]
impl NewPage for FakePage {
    async fn set_timezone(&mut self, _: &str) -> Result<(), ScrapeError> {
        Ok(())
    }
    async fn set_geolocation(&mut self, _: Geolocation) -> Result<(), ScrapeError> {
        Ok(())
    }
}

#[async_trait]
impl BrowserPage for FakePage {
    fn generation(&self) -> u64 {
        self.generation
    }
    fn hold(&mut self, place: nr_shared::machine::Place) {
        self.place = Some(place);
    }
    fn vacate(&mut self) {
        self.place = None;
    }
    async fn prepare(
        &mut self,
        policy: Arc<dyn RequestPolicy>,
        _: crate::interfaces::Traffic,
        _: tokio::time::Instant,
    ) -> Result<(), ScrapeError> {
        let unread = unread(&*policy).await;
        self.left_out.lock().unwrap().push(unread);
        if self.stale.load(Ordering::SeqCst) {
            return Err(ScrapeError::engine("fake", "the parked page went stale"));
        }
        Ok(())
    }
    async fn apply_session(
        &mut self,
        _: &SessionBundle,
        _: nr_shared::time::Clock,
    ) -> Result<(), ScrapeError> {
        Ok(())
    }
    fn watch_way(
        &self,
        _: &str,
        _: &crate::interfaces::EngineNotes,
    ) -> Option<crate::net::forward::WayWatch> {
        None
    }
    /// What the page's life commits first: the browser's goto returns at that commit.
    async fn goto(&mut self, url: &str, _: Instant) -> Result<Commit, ScrapeError> {
        if let Some(client) = &self.client {
            let mut request = client.get(url);
            if let Some(cookie) = &self.cookie {
                request = request.header("cookie", cookie);
            }
            let send = request.send();
            let response = tokio::task::spawn_blocking(move || real_io().block_on(send))
                .await
                .unwrap()
                .map_err(|e| ScrapeError::engine("fake navigation", e))?;
            if let Some(set) = response.headers().get("set-cookie") {
                let pair = set.to_str().unwrap().split(';').next().unwrap();
                self.cookie = Some(pair.to_string());
            }
        }
        self.shown.lock().unwrap().url = Some(url.to_string());
        self.set_up.lock().unwrap().push(format!("goto {url}"));
        if self.downloads {
            return Err(crate::engine::cdp::navigate::net_error("net::ERR_ABORTED"));
        }
        self.live();
        let error_page = self.life.0.iter().find_map(|(_, step)| match step {
            Step::Event(PageEvent::Committed { error_page, .. }) => Some(*error_page),
            _ => None,
        });
        Ok(if error_page == Some(true) {
            Commit::ErrorPage
        } else {
            Commit::Document
        })
    }
    async fn response(&self) -> Result<Option<DocumentResponse>, ScrapeError> {
        let url = self.shown.lock().unwrap().url.clone();
        let headers = match self.content_type {
            Some(named) => header_map(&[("content-type", named)]),
            None => HeaderMap::new(),
        };
        Ok(url.map(|url| DocumentResponse {
            status: self.status,
            headers,
            url,
        }))
    }
    async fn sent_body(&mut self) -> Result<Bytes, ScrapeError> {
        Ok(Bytes::from(self.shown.lock().unwrap().html.clone()))
    }
    async fn output(&mut self, _: &Format, _: Instant) -> Result<Bytes, ScrapeError> {
        let made = self
            .pictures
            .as_ref()
            .expect("no output of the browser's own was asked for");
        let top = self.shown.lock().unwrap().top;
        self.scrolls
            .lock()
            .unwrap()
            .push(format!("picture at {top}"));
        self.shown.lock().unwrap().read(Read::Picture)?;
        made.fetch_add(1, Ordering::SeqCst);
        Ok(Bytes::from_static(b"png"))
    }
    async fn session_state(&mut self) -> Result<SessionState, ScrapeError> {
        Ok(SessionState::default())
    }
    async fn report(&mut self) -> Result<BrowserReport, ScrapeError> {
        Ok(BrowserReport {
            product: "Chrome".into(),
            version: "158.0.8127.88".into(),
            platform: "Linux".into(),
            navigator_platform: "Linux x86_64".into(),
            client_hints: crate::interfaces::bundle::sample::built_in()
                .client_hints
                .clone(),
        })
    }
    async fn accept_any_certificate(&mut self) -> Result<(), ScrapeError> {
        if !self.measurable.load(Ordering::SeqCst) {
            return Err(ScrapeError::engine("fake", "cannot"));
        }
        self.trusting.fetch_add(1, Ordering::SeqCst);
        let client = reqwest::Client::builder()
            .danger_accept_invalid_certs(true)
            .build()
            .unwrap();
        self.client = Some(client);
        Ok(())
    }
    async fn idle(&mut self) -> bool {
        self.idled.fetch_add(1, Ordering::SeqCst);
        true
    }
    async fn close(self) {}
}

/// Where the fake's HTTPS client does its I/O: a runtime of its own, kept
/// for the test binary's life. Awaited from a blocking task, which keeps a
/// paused clock from advancing while the I/O (the engine's capture
/// endpoint's included) is in flight.
fn real_io() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap()
    })
}

/// A task's step: the page, loaded whole.
const TASK_STEP: StepIs = (Delivers::Page, Loads::Whole);
/// A step for the session it captures, loading the least.
const SESSION_STEP: StepIs = (Delivers::Session, Loads::Least);

/// What a step delivers and how much it loads.
type StepIs = (Delivers, Loads);

fn ctx((delivers, loads): StepIs) -> FetchContext {
    let mut job: ScrapeJob = serde_json::from_value(serde_json::json!({
        "task_id": "00000000-0000-0000-0000-000000000000", "step_id": 0, "delivers": "page", "loads": "whole",
        "url": "https://a.example/", "site": {"origin": "https://a.example", "template": null},
        "proxy": null,
        "route": {"state": "new"}, "capture_session": true,
        "actions": [{"type": "press", "key": "Enter"}], "deadline_at_ms": 0, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
    }))
    .unwrap();
    job.delivers = delivers;
    job.loads = loads;
    FetchContext {
        job,
        session: None,
        claimed_at_ms: 0,
        clock: nr_shared::time::Clock::simulated(0),
        files: Vec::new(),
        deadline: Instant::now() + Duration::from_secs(60),
        notes: EngineNotes::default(),
        traffic: Traffic::default(),
    }
}

/// The engine of these tests, with what the runtime gives it.
type Engine = Equipped<HeavyEngine<FakeBrowser>>;

/// The engine's pages and steps in these tests: four pages open at once
/// and eight steps, and room for `parked` pages more and the measurement page.
fn sizes(parked: usize) -> HeavySizes {
    HeavySizes {
        pages: nr_testing::machine::places(4),
        room: 4 + parked + 1,
        steps: nr_testing::machine::places(8),
    }
}

fn engine_with(browser: FakeBrowser, judge: Judge, parked: usize) -> Engine {
    Equipped::new(
        HeavyEngine::new(sizes(parked), move |_| browser),
        judge,
        crate::actions::Programs::default(),
    )
}

fn no_rules() -> Judge {
    crate::judge::judges::without_rules(Arc::new(nr_testing::site::PassThrough))
}

fn engine(actions: Arc<AtomicUsize>) -> Engine {
    engine_with(
        FakeBrowser {
            actions,
            ..FakeBrowser::default()
        },
        no_rules(),
        0,
    )
}

/// Its pages load what they are sent to (the capture endpoint) for real.
fn measurable() -> (Engine, Arc<AtomicU64>, Arc<AtomicUsize>) {
    let generation = Arc::new(AtomicU64::new(1));
    let trusting = Arc::new(AtomicUsize::new(0));
    let engine = engine_with(
        FakeBrowser {
            generation: generation.clone(),
            trusting: trusting.clone(),
            measurable: Arc::new(AtomicBool::new(true)),
            ..FakeBrowser::default()
        },
        no_rules(),
        0,
    );
    (engine, generation, trusting)
}
#[tokio::test(start_paused = true)]
async fn a_captured_session_records_the_measured_browser() {
    let (engine, _, _) = measurable();
    engine.reach().await.unwrap();
    let page = engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
    let identity = page
        .session
        .expect("captured")
        .expect("an identity")
        .identity;
    assert_eq!(identity.describe(), "Chrome 158.0.8127.88 on Linux");
    // What the page's client sent on its second navigation, the cookie
    // the first set holding its place.
    let names: Vec<&str> = identity.headers.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"cookie"), "{names:?}");
    let cookie = identity.headers.iter().find(|(n, _)| n == "cookie");
    assert_eq!(cookie.map(|(_, v)| v.as_str()), Some(""));
    // Its connection, as the endpoint saw it: TLS 1.3 to a named host,
    // HTTP/2 with its preface.
    assert!(
        identity.transport.tls.ja4_r.starts_with("t13d"),
        "{}",
        identity.transport.tls.ja4_r
    );
    assert!(!identity.transport.http2.settings.is_empty());
    assert_eq!(identity.transport.http2.pseudo_header_order.len(), 7);
}

#[tokio::test(start_paused = true)]
async fn a_browser_is_measured_once_per_start() {
    let (engine, generation, trusting) = measurable();
    engine.reach().await.unwrap();
    assert_eq!(
        trusting.load(Ordering::SeqCst),
        0,
        "not measured when reached"
    );
    for _ in 0..2 {
        let page = engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
        assert!(page.session.unwrap().is_ok());
    }
    assert_eq!(trusting.load(Ordering::SeqCst), 1, "measured once");
    // A replaced browser is measured again; its first capture waits for it.
    generation.store(2, Ordering::SeqCst);
    let page = engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
    assert!(page.session.unwrap().is_ok());
    assert_eq!(trusting.load(Ordering::SeqCst), 2);
}

/// A session step's page is opened told to leave out every asset the session
/// does not depend on (the browser's measurement page, nothing).
#[tokio::test(start_paused = true)]
async fn a_session_steps_page_leaves_out_its_assets() {
    let left_out = Arc::new(Mutex::new(Vec::new()));
    let engine = engine_with(
        FakeBrowser {
            left_out: left_out.clone(),
            ..FakeBrowser::default()
        },
        no_rules(),
        0,
    );
    engine.reach().await.unwrap();
    engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
    let opened = left_out.lock().unwrap().clone();
    let least = Load::of(SESSION_STEP.0, SESSION_STEP.1).left_out(false);
    let least: Vec<_> = KINDS.into_iter().filter(|k| least.contains(k)).collect();
    assert!(opened.contains(&least), "{opened:?}");
    assert!(opened.contains(&Vec::new()), "{opened:?}");
}

/// Even with a screenshot, no video or audio. A screenshot shows images, so
/// only a step without one leaves them out; fonts load either way.
#[tokio::test(start_paused = true)]
async fn a_users_step_leaves_out_media_and_images_only_with_no_picture() {
    use RequestKind::{Image, Media};
    for (files, left_out) in [
        (vec![nr_testing::formats::PICTURE.format], vec![Media]),
        (Vec::new(), vec![Image, Media]),
    ] {
        let opened = Arc::new(Mutex::new(Vec::new()));
        let engine = engine_with(
            FakeBrowser {
                life: Life(vec![
                    (0, Step::Html(article())),
                    (20, commit("https://a.example/")),
                    (60, parsed()),
                    (60, rest(40)),
                    (61, rest(40)),
                ]),
                pictures: Some(Arc::new(AtomicUsize::new(0))),
                left_out: opened.clone(),
                ..FakeBrowser::default()
            },
            crate::judge::judges::base(),
            4,
        );
        engine.reach().await.unwrap();
        let mut ctx = ctx(TASK_STEP);
        ctx.files = files;
        engine.fetch(&ctx).await.unwrap();
        let opened = opened.lock().unwrap().clone();
        assert!(opened.contains(&left_out), "{left_out:?}: {opened:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_browser_that_cannot_be_measured_earns_no_session() {
    let engine = engine(Arc::new(AtomicUsize::new(0)));
    engine.reach().await.unwrap();
    let page = engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
    let ScrapeError::Failed(failure) = page.session.expect("a capture was asked").unwrap_err()
    else {
        panic!("the measurement's failure is the step's own");
    };
    assert_eq!(failure.reason, FailureReason::Engine);
    assert!(
        failure.message.contains("not measured"),
        "{}",
        failure.message
    );
}

/// A session holding localStorage for the page's origin.
fn session_with_storage() -> Arc<SessionBundle> {
    let mut state = SessionState::default();
    state.local_storage.insert(
        "https://a.example".to_string(),
        std::collections::BTreeMap::from([("k".to_string(), "v".to_string())]),
    );
    Arc::new(SessionBundle::new(
        "https://a.example",
        0,
        SessionCapture {
            identity: (*crate::interfaces::bundle::sample::built_in()).clone(),
            asked_hints: BTreeMap::default(),
            state,
        },
    ))
}

#[tokio::test(start_paused = true)]
async fn a_page_is_taken_only_with_the_sessions_local_storage_in_it() {
    let set = serde_json::json!(["https://a.example", {"failed": []}]);
    let refused = serde_json::json!(
        ["https://a.example", {"failed": [{"key": "k", "why": "QuotaExceededError"}]}]
    );
    for (report, why) in [
        (Some(set), None),
        (
            Some(refused),
            Some("entry `k` of https://a.example not set"),
        ),
        // The storage script never ran in the document.
        (None, Some("the storage script did not run")),
    ] {
        let engine = engine_with(
            FakeBrowser {
                storage_report: report,
                ..FakeBrowser::default()
            },
            no_rules(),
            0,
        );
        let mut ctx = ctx(TASK_STEP);
        ctx.job.capture_session = false;
        ctx.session = Some(session_with_storage());
        let done = engine.fetch(&ctx).await.map(drop);
        match why {
            None => done.unwrap(),
            Some(why) => {
                let failure = failure(done);
                assert_eq!(
                    failure.reason,
                    FailureReason::Engine,
                    "never the site's nor the session's"
                );
                assert!(
                    failure.message.contains("session localStorage"),
                    "{}",
                    failure.message
                );
                assert!(failure.message.contains(why), "{}", failure.message);
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_failed_measurement_is_made_again_for_the_next_step_that_needs_it() {
    let measurable = Arc::new(AtomicBool::new(false));
    let trusting = Arc::new(AtomicUsize::new(0));
    let engine = engine_with(
        FakeBrowser {
            measurable: measurable.clone(),
            trusting: trusting.clone(),
            ..FakeBrowser::default()
        },
        no_rules(),
        0,
    );
    engine.reach().await.unwrap();
    let page = engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
    assert!(page.session.unwrap().is_err(), "the measurement failed");
    assert_eq!(trusting.load(Ordering::SeqCst), 0);
    measurable.store(true, Ordering::SeqCst);
    // A step that captures nothing does not need it: not measured again.
    let mut plain = ctx(TASK_STEP);
    plain.job.capture_session = false;
    let page = engine.fetch(&plain).await.unwrap();
    assert!(page.session.is_none());
    assert_eq!(trusting.load(Ordering::SeqCst), 0);
    // A step that captures one does: measured again, and it captures.
    let page = engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
    assert!(page.session.unwrap().is_ok());
    assert_eq!(trusting.load(Ordering::SeqCst), 1);
}

/// How long a fetch of this kind took on a page living `life`, judged by
/// the seed's rules, how many actions it ran, and what the engine noted.
async fn fetch_living(kind: StepIs, life: Life) -> (Duration, usize, crate::interfaces::Noted) {
    let (took, done, actions, noted) = try_living(kind, life).await;
    done.unwrap();
    (took, actions, noted)
}

/// [`fetch_living`] for a fetch that may fail.
async fn try_living(
    kind: StepIs,
    life: Life,
) -> (
    Duration,
    Result<(), ScrapeError>,
    usize,
    crate::interfaces::Noted,
) {
    let actions = Arc::new(AtomicUsize::new(0));
    let engine = engine_with(
        FakeBrowser {
            actions: actions.clone(),
            life,
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        0,
    );
    let ctx = ctx(kind);
    let started = Instant::now();
    let done = engine.fetch(&ctx).await.map(drop);
    (
        started.elapsed(),
        done,
        actions.load(Ordering::SeqCst),
        ctx.notes.noted(),
    )
}

/// The failure a fetch ended with.
fn failure(done: Result<(), ScrapeError>) -> nr_shared::model::Failure {
    match done {
        Err(err @ (ScrapeError::Failed(_) | ScrapeError::Engine { .. })) => {
            err.failure(crate::judge::outcome::Attempt::default())
        }
        other => panic!("not a step failure: {other:?}"),
    }
}

/// What the probe reads of a page with a loader the walk brought back in
/// its view.
fn loader_in_view() -> Step {
    Step::Read {
        pieces: 40,
        unidled: false,
        content: 200,
        brought_back: 1,
    }
}

/// A page whose loader in view waits for its own data, which never comes:
/// `live-loaders-in-view` holds it for good.
fn never_ready() -> Life {
    Life(vec![
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (
            5,
            sent("d", "https://a.example/api/never", RequestKind::Data),
        ),
        (10, parsed()),
        (10, loader_in_view()),
        (20, loader_in_view()),
    ])
}

/// The base seed's time for a document to become ready.
fn cap() -> Duration {
    crate::judge::judges::base().set().ready().most()
}

/// The base seed's time for a check to pass, from when it was found, its vendor not at work.
fn check_time() -> Duration {
    Duration::from_millis(crate::judge::judges::base().set().ready().check_ms)
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// An article with a part under it that says it failed to load, beside a
/// button to try again; `drawing`: what the browser drew of the page.
fn with_a_failed_part(drawing: serde_json::Value) -> Life {
    let page = article().replace(
        "</main>",
        "</main><div><p>Failed to load the comments</p><button>Retry</button></div>",
    );
    Life(vec![
        (0, Step::Html(page)),
        (0, Step::Drawing(drawing)),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(40)),
        (20, rest(40)),
    ])
}

#[tokio::test(start_paused = true)]
async fn a_page_is_judged_by_what_its_browser_drew_of_it() {
    // The markup shows the failed part.
    let no_drawing = with_a_failed_part(serde_json::Value::Null);
    let (_, _, noted) = fetch_living(TASK_STEP, no_drawing).await;
    assert_eq!(
        noted.verdict().and_then(|v| v.rule).as_deref(),
        Some("load-failed")
    );
    // The browser did not draw that part (the page's style sheet hides it):
    // read with the page's HTML, that is what the judge reads as shown.
    let drawing = serde_json::json!({
        "elements": "body main h1 p p p p p p div p button",
        "undrawn": [9, 12],
    });
    let (took, _, noted) = fetch_living(TASK_STEP, with_a_failed_part(drawing)).await;
    assert_eq!(took, ms(20));
    assert_eq!(noted.verdict().and_then(|v| v.rule), None, "whole");
}

#[tokio::test(start_paused = true)]
async fn a_page_whole_on_arrival_is_taken_at_its_parse() {
    let life = Life(vec![
        (0, Step::Html(article())),
        (20, commit("https://a.example/")),
        (60, parsed()),
        (60, rest(40)),
        (61, rest(40)),
        (80, loaded()),
    ]);
    let (took, actions, noted) = fetch_living(TASK_STEP, life).await;
    assert_eq!(took, ms(61), "no wait beyond what the page does");
    assert_eq!(actions, 1);
    assert_eq!(noted.page.committed, Some(ms(20)));
    assert_eq!(noted.page.dom_content_loaded, Some(ms(60)));
    assert_eq!(noted.page.ready, Some(ms(61)));
    // The step's press left the page unread, read again before it was at rest: the rule that held
    // it last.
    assert_eq!(noted.page.ready_held_by.as_deref(), Some("live-unread"));
}

/// A late script that comes within the time a request is given (2 s).
#[tokio::test(start_paused = true)]
async fn a_late_script_of_the_page_holds_it_until_it_comes() {
    let script = "https://a.example/late.js";
    let life = Life(vec![
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (40, sent("s", script, RequestKind::Script)),
        (50, parsed()),
        (50, rest(40)),
        (60, rest(40)),
        (1_500, ended("s")),
        (1_510, rest(60)),
        (1_520, rest(60)),
    ]);
    let (took, _, noted) = fetch_living(TASK_STEP, life).await;
    // Its end is the page's work: it rests once its main thread was idle
    // `after_work_ms` (100 ms) after it.
    assert_eq!(took, ms(1_600));
    assert_eq!(
        noted.page.ready_held_by.as_deref(),
        Some("live-unread"),
        "after the press"
    );
    assert_eq!(noted.verdict().and_then(|v| v.rule), None, "whole");
}

/// A whole page that keeps a loader brought back in its view for good (a
/// part loaded on a visitor's hover, a wrapper named for what it once
/// loaded): with no data request to its own site open (a `blob:` script is
/// none), the loader stands for nothing on its way, and the page is taken
/// at rest, not failed at its cap; while its data request is open, the
/// loader holds it.
#[tokio::test(start_paused = true)]
async fn a_loader_brought_back_holds_the_page_only_while_its_data_is_on_its_way() {
    let standing = loader_in_view();
    let life = Life(vec![
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (
            5,
            sent("d", "https://a.example/api/items", RequestKind::Data),
        ),
        // A script of the page's own making, which the browser never
        // tells ended: no network, nothing on its way.
        (
            6,
            sent("b", "blob:https://a.example/5f2c", RequestKind::Script),
        ),
        (10, parsed()),
        (10, standing.clone()),
        (20, standing.clone()),
        (3_000, ended("d")),
        (3_010, standing),
    ]);
    let (took, _, noted) = fetch_living(TASK_STEP, life).await;
    assert_eq!(
        took,
        ms(3_100),
        "held by the loader until its request ended"
    );
    // Then until the probe read the page after that end (what it read
    // before, the loader among it, is not of the page as it is now), and
    // its main thread was idle `after_work_ms` (100 ms) after it.
    assert_eq!(
        noted.page.ready_held_by.as_deref(),
        Some("live-unread"),
        "after the press"
    );
    assert_eq!(noted.verdict().and_then(|v| v.rule), None, "whole");
}

/// A data request, or a script of the page's own site (one whose host's
/// tunnel hangs), that never ends.
#[tokio::test(start_paused = true)]
async fn a_request_that_never_ends_holds_the_page_only_while_young() {
    for (url, kind) in [
        ("https://a.example/api/stream", RequestKind::Data),
        ("https://a.example/consent/cmp.js", RequestKind::Script),
    ] {
        let life = Life(vec![
            (0, Step::Html(article())),
            (0, commit("https://a.example/")),
            (5, sent("never", url, kind)),
            (10, parsed()),
            (10, rest(40)),
            (20, rest(40)),
        ]);
        let (took, _, noted) = fetch_living(TASK_STEP, life).await;
        assert_eq!(took, ms(2_005), "by the rule's 2 s, not at the page's cap");
        assert_eq!(
            noted.page.ready_held_by.as_deref(),
            Some("live-unread"),
            "after the press"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_that_keeps_navigating_is_given_up_at_once() {
    // A page that sends itself on to another document every 100 ms.
    let mut life = vec![(0, Step::Html(article()))];
    for n in 0..30 {
        life.push((n * 100, sets_off()));
        life.push((n * 100, commit(&format!("https://a.example/{n}"))));
    }
    let (took, done, _, noted) = try_living(TASK_STEP, Life(life)).await;
    assert_eq!(took, ms(2_000), "at its 21st document, not at its cap");
    let f = failure(done);
    assert_eq!(f.reason, FailureReason::NotWhole);
    assert!(
        f.message
            .contains("(`kept-navigating`), 21 documents committed, more than 20"),
        "{}",
        f.message
    );
    assert_eq!(noted.page.ready_held_by.as_deref(), Some("kept-navigating"));
}

#[tokio::test(start_paused = true)]
async fn a_page_still_loading_at_its_time_fails_naming_the_rule() {
    let (took, done, _, noted) = try_living(TASK_STEP, never_ready()).await;
    let cap = cap();
    assert_eq!(took, cap, "at its cap, not later");
    let f = failure(done);
    assert_eq!(f.reason, FailureReason::NotWhole);
    // It fails at its bound with nothing more done on it: the step's press never runs, and the
    // rule that holds it is the one its loaders hold.
    assert_eq!(
        f.message,
        format!(
            "page still incomplete when its time to become ready ({} ms) ran out, {} ms after \
             its document's commit: rule `live-loaders-in-view` still held \
             (loaders_brought_back 1, own_data_open 1, parts_held 0); 1 open, the oldest first: \
             https://a.example/api/never",
            cap.as_millis(),
            cap.as_millis(),
        )
    );
    assert_eq!(noted.page.ready_held_by.as_deref(), Some("live-loaders-in-view"));
    assert_eq!(noted.page.ready, Some(cap));
}

#[tokio::test(start_paused = true)]
async fn a_page_still_loading_near_the_steps_deadline_fails_in_the_steps_time() {
    let engine = engine_with(
        FakeBrowser {
            life: never_ready(),
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        0,
    );
    let mut ctx = ctx(TASK_STEP);
    ctx.deadline = Instant::now() + ms(3_000);
    let started = Instant::now();
    let f = failure(engine.fetch(&ctx).await.map(drop));
    // Watched until the time to read the page is all that is left, so the
    // page fails as one before the runtime stops the step at its deadline.
    assert_eq!(started.elapsed(), ms(3_000) - ready::READ_TIME);
    assert_eq!(f.reason, FailureReason::Timeout);
    assert!(
        f.message.starts_with(
            "page still incomplete when the step's time ran out, 2000 ms after its document's commit: \
             rule `live-requests-open` still held"
        ),
        "{}",
        f.message
    );
}

#[tokio::test(start_paused = true)]
async fn nothing_is_made_of_a_page_that_failed_and_it_is_not_parked() {
    let pictures = Arc::new(AtomicUsize::new(0));
    let engine = engine_with(
        FakeBrowser {
            life: never_ready(),
            pictures: Some(pictures.clone()),
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        4,
    );
    let mut ctx = ctx(TASK_STEP);
    ctx.files = vec![nr_testing::formats::PICTURE.format];
    let f = failure(engine.fetch(&ctx).await.map(drop));
    assert_eq!(f.reason, FailureReason::NotWhole);
    assert_eq!(pictures.load(Ordering::SeqCst), 0, "no picture of it");
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(engine.warm().len(), 0, "closed, not parked");

    // The same browser makes its picture of a page that became whole.
    let engine = engine_with(
        FakeBrowser {
            life: Life(vec![
                (0, Step::Html(article())),
                (20, commit("https://a.example/")),
                (60, parsed()),
                (60, rest(40)),
                (61, rest(40)),
            ]),
            pictures: Some(pictures.clone()),
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        4,
    );
    let page = engine.fetch(&ctx).await.unwrap();
    assert_eq!(page.files.len(), 1);
    assert_eq!(pictures.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn each_document_has_its_own_time() {
    let life = Life(vec![
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (
            5,
            sent("d", "https://a.example/api/never", RequestKind::Data),
        ),
        (10, parsed()),
        (10, loader_in_view()),
        (20, loader_in_view()),
        (15_000, sets_off()),
        (15_000, commit("https://a.example/next")),
        (
            15_005,
            sent("e", "https://a.example/api/never", RequestKind::Data),
        ),
        (15_010, parsed()),
        (15_010, loader_in_view()),
        (15_020, loader_in_view()),
    ]);
    let (took, done, _, _) = try_living(TASK_STEP, life).await;
    assert_eq!(took, ms(15_000) + cap());
    assert_eq!(failure(done).reason, FailureReason::NotWhole);
}

/// A click that takes the page to another document: it sets off at once, and the document it goes
/// to is whole once its late script came, 800 ms after the click.
fn goes_on_click() -> Life {
    Life(vec![
        (0, sets_off()),
        (300, Step::Html(another_article())),
        (300, commit("https://a.example/next")),
        (
            305,
            sent("s", "https://a.example/late.js", RequestKind::Script),
        ),
        (310, parsed()),
        (310, rest(40)),
        (800, ended("s")),
        (810, rest(60)),
        (820, rest(60)),
    ])
}

/// A step whose request's `actions` are acted on a page living `Life::whole`, which goes as
/// `clicked` from each click on: how long it took, how it ended, each click and press with the
/// documents the page had committed then, and what the engine noted.
async fn acting_on(
    actions: serde_json::Value,
    clicked: Life,
) -> (
    Duration,
    Result<(), ScrapeError>,
    Vec<String>,
    crate::interfaces::Noted,
) {
    let acted_on = Arc::<Mutex<Vec<String>>>::default();
    let engine = engine_with(
        FakeBrowser {
            clicked: Some(clicked),
            acted_on: acted_on.clone(),
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        0,
    );
    let mut ctx = ctx(TASK_STEP);
    ctx.job.actions = serde_json::from_value(actions).unwrap();
    let started = Instant::now();
    let done = engine.fetch(&ctx).await.map(drop);
    let acted_on = acted_on.lock().unwrap().clone();
    (started.elapsed(), done, acted_on, ctx.notes.noted())
}

#[tokio::test(start_paused = true)]
async fn a_judge_waits_for_the_document_a_click_went_to_and_the_next_action_runs_on_it() {
    let (took, done, acted_on, noted) = acting_on(
        serde_json::json!([
            {"type": "click", "selector": "#go"},
            {"type": "judge"},
            {"type": "press", "key": "Enter"}
        ]),
        goes_on_click(),
    )
    .await;
    done.unwrap();
    assert_eq!(acted_on, ["click on 1", "press on 2"]);
    assert!(took >= ms(900), "{took:?}");
    assert_eq!(noted.document, 2);
    // With no judge the next action runs at once, on the page the click left.
    let (_, done, acted_on, _) = acting_on(
        serde_json::json!([
            {"type": "click", "selector": "#go"},
            {"type": "press", "key": "Enter"}
        ]),
        goes_on_click(),
    )
    .await;
    done.unwrap();
    assert_eq!(acted_on, ["click on 1", "press on 1"]);
}

#[tokio::test(start_paused = true)]
async fn a_judge_whose_page_is_not_whole_at_its_time_fails_the_step_as_not_whole() {
    let never = Life(vec![
        (0, sets_off()),
        (300, Step::Html(another_article())),
        (300, commit("https://a.example/next")),
        (
            305,
            sent("d", "https://a.example/api/never", RequestKind::Data),
        ),
        (310, parsed()),
        (310, loader_in_view()),
        (320, loader_in_view()),
    ]);
    let (took, done, acted_on, noted) = acting_on(
        serde_json::json!([
            {"type": "click", "selector": "#go"},
            {"type": "judge"},
            {"type": "press", "key": "Enter"}
        ]),
        never,
    )
    .await;
    let f = failure(done);
    assert_eq!(f.reason, FailureReason::NotWhole);
    assert!(
        f.message.contains("https://a.example/api/never"),
        "{}",
        f.message
    );
    // The document the click went to has its own time, from its commit.
    assert!(
        took >= ms(300) + cap() && took < ms(400) + cap(),
        "{took:?}"
    );
    assert_eq!(acted_on, ["click on 1"], "nothing runs after the judge");
    assert_eq!(
        noted.page.ready_held_by.as_deref(),
        Some("live-loaders-in-view")
    );
}

#[tokio::test(start_paused = true)]
async fn a_judge_in_a_loop_waits_for_each_document_the_loop_goes_to() {
    let (_, done, acted_on, noted) = acting_on(
        serde_json::json!([
            {"type": "loop", "times": 3, "actions": [
                {"type": "click", "selector": "#next"},
                {"type": "judge"}
            ]},
            {"type": "press", "key": "Enter"}
        ]),
        goes_on_click(),
    )
    .await;
    done.unwrap();
    assert_eq!(
        acted_on,
        ["click on 1", "click on 2", "click on 3", "press on 4"]
    );
    assert_eq!(
        noted.loops,
        [LoopRun {
            action: 0,
            turns: 3,
            ended: None,
        }]
    );
}

/// How a document the page went to failed, as the browser tells it.
struct Failed {
    /// The status of the reply it got (none: it got none).
    status: Option<u16>,
    /// The browser's error.
    error: &'static str,
    /// The browser failed it for its reply alone (an error status with no
    /// body): that reply's headers.
    bodyless: Option<HeaderMap>,
}

impl Failed {
    /// An error status with no body, which the browser does not show.
    fn bodyless(status: u16) -> Self {
        Self::bodyless_with(status, HeaderMap::new())
    }

    fn bodyless_with(status: u16, headers: HeaderMap) -> Self {
        Self {
            status: Some(status),
            error: "net::ERR_HTTP_RESPONSE_CODE_FAILURE",
            bodyless: Some(headers),
        }
    }

    /// Failed on its way, after the reply with `status` (none: before
    /// one came).
    fn on_its_way(status: Option<u16>, error: &'static str) -> Self {
        Self {
            status,
            error,
            bodyless: None,
        }
    }
}

/// A page of `html` that goes on to a document that `failed`: the
/// browser's own error page commits in its place. The page shows `html`
/// with a script still on its way, so that it is judged as it loads and is
/// not handed over before it goes.
async fn goes_to_a_failed_document(html: String, failed: Failed) -> ScrapeError {
    let life = Life(vec![
        (0, Step::Html(html)),
        (0, commit("https://a.example/")),
        (
            5,
            sent("s", "https://a.example/never.js", RequestKind::Script),
        ),
        (10, parsed()),
        (10, rest(5)),
        (1_500, Step::Event(PageEvent::NavigationStarted)),
        (
            1_550,
            Step::Event(PageEvent::DocumentFailed(
                crate::engine::live::DocumentFailure {
                    url: "https://a.example/next".into(),
                    status: failed.status,
                    error: failed.error.into(),
                    bodyless: failed.bodyless,
                },
            )),
        ),
        (
            1_600,
            Step::Event(PageEvent::Committed {
                url: "chrome-error://chromewebdata/".into(),
                error_page: true,
            }),
        ),
    ]);
    let (took, done, _, _) = try_living(TASK_STEP, life).await;
    assert_eq!(took, ms(1_600));
    done.unwrap_err()
}

/// Through a proxy seed's exit.
fn through_a_proxy() -> crate::judge::outcome::Attempt {
    crate::judge::outcome::Attempt {
        used_proxy: true,
        exit_seed: true,
        for_page: true,
        ..crate::judge::outcome::Attempt::default()
    }
}

/// A document the page went to that the site answered with an error status
/// and no body, after a check the page showed (a site behind a check that
/// answers the page's next document 405): the site's reply, which the
/// judge says is the check's refusal, carrying what the browser told of
/// it.
#[tokio::test(start_paused = true)]
async fn a_document_with_no_page_after_a_check_is_the_checks_refusal() {
    let err = goes_to_a_failed_document(challenge(), Failed::bodyless(405)).await;
    assert!(matches!(err, ScrapeError::WentTo { .. }), "{err:?}");
    let failure = err.failure(crate::judge::outcome::Attempt::default());
    assert_eq!(failure.reason, FailureReason::Blocked);
    assert_eq!(
        failure
            .check
            .as_deref()
            .map(nr_shared::model::CheckId::as_str),
        Some("passes-by-itself")
    );
    assert_eq!(
        failure.message,
        "the page went to a document its tool showed its own error page for: \
         https://a.example/next: answered 405, net::ERR_HTTP_RESPONSE_CODE_FAILURE: \
         what the page showed before it: site challenged (passes-by-itself) \
         (status 200, rule `challenge-heading`)"
    );
}

/// After a page no judgement failed, such a document is the site's reply
/// with its status and no body, to an address the page went to by itself:
/// one that does not exist there is the site's doing, not the request's.
#[tokio::test(start_paused = true)]
async fn a_document_with_no_page_after_a_page_is_its_status() {
    for (status, reason) in [
        (404, FailureReason::HttpStatus),
        (500, FailureReason::HttpStatus),
        (403, FailureReason::Blocked),
    ] {
        let err = goes_to_a_failed_document(article(), Failed::bodyless(status)).await;
        let failure = err.failure(crate::judge::outcome::Attempt::default());
        assert_eq!(failure.reason, reason, "{status}");
        assert_eq!(failure.check, None);
        assert!(
            failure.message.ends_with(&format!("http status {status}")),
            "{}",
            failure.message
        );
    }
}

/// A 502 the proxy wrote for a plain-HTTP site it could not reach (a
/// header only a proxy writes) is the way to the site breaking, not the
/// site's reply, whatever the page showed before.
#[tokio::test(start_paused = true)]
async fn a_bodyless_gateway_error_the_proxy_wrote_is_the_exits() {
    let mut headers = HeaderMap::new();
    headers.insert("proxy-status", http::HeaderValue::from_static("error"));
    for html in [article(), challenge()] {
        let err =
            goes_to_a_failed_document(html, Failed::bodyless_with(502, headers.clone())).await;
        let failure = err.failure(through_a_proxy());
        assert_eq!(
            failure.reason,
            FailureReason::Connect,
            "{}",
            failure.message
        );
    }
    // One the site wrote is the site's.
    let err = goes_to_a_failed_document(article(), Failed::bodyless(502)).await;
    assert_eq!(
        err.failure(through_a_proxy()).reason,
        FailureReason::HttpStatus
    );
}

/// A document that failed on its way fails its step as what broke, as the
/// browser's own error says, with the document's address, the status of the
/// reply it got and that error as its cause: one that got no reply, and one
/// whose success reply's body then broke, which is no reply with no body.
#[tokio::test(start_paused = true)]
async fn a_document_that_failed_on_its_way_fails_with_the_browsers_error() {
    use crate::interfaces::NetError;
    for (failed, told, kind, reason) in [
        (
            Failed::on_its_way(None, "net::ERR_CONNECTION_RESET"),
            "no reply, net::ERR_CONNECTION_RESET",
            NetError::Reset,
            FailureReason::Connect,
        ),
        (
            Failed::on_its_way(None, "net::ERR_NAME_NOT_RESOLVED"),
            "no reply, net::ERR_NAME_NOT_RESOLVED",
            NetError::Dns,
            FailureReason::NoSuchHost,
        ),
        (
            Failed::on_its_way(Some(200), "net::ERR_HTTP2_PROTOCOL_ERROR"),
            "answered 200, net::ERR_HTTP2_PROTOCOL_ERROR",
            NetError::Reset,
            FailureReason::Connect,
        ),
        (
            Failed::on_its_way(Some(200), "net::ERR_CONTENT_LENGTH_MISMATCH"),
            "answered 200, net::ERR_CONTENT_LENGTH_MISMATCH",
            NetError::Protocol,
            FailureReason::Engine,
        ),
    ] {
        let err = goes_to_a_failed_document(challenge(), failed).await;
        assert!(
            matches!(&err, ScrapeError::Network { kind: k, .. } if *k == kind),
            "{err:?}"
        );
        let failure = err.failure(crate::judge::outcome::Attempt::default());
        assert_eq!(failure.reason, reason, "{told}");
        assert_eq!(
            failure.message,
            format!(
                "the page went to a document the browser showed its own error page for: \
                 https://a.example/next: {told}"
            )
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_challenge_is_waited_out_until_its_page_lets_the_browser_in() {
    let life = Life(vec![
        (0, Step::Html(challenge())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(5)),
        (1_500, Step::Event(PageEvent::NavigationStarted)),
        (1_600, commit("https://a.example/")),
        (1_600, Step::Html(article())),
        (1_650, parsed()),
        (1_650, rest(40)),
        (1_660, rest(40)),
    ]);
    let (took, actions, noted) = fetch_living(SESSION_STEP, life).await;
    assert_eq!(
        took,
        ms(1_650),
        "a session step ends at the let-in document's parse"
    );
    assert_eq!(actions, 0, "no actions");
    assert_eq!(noted.verdict().and_then(|v| v.rule), None);
}

/// The documents the page had committed at each move of the pointer, in a
/// step of `kind` on a page living `life`.
async fn hand_moved(kind: StepIs, life: Life) -> Vec<u64> {
    let browser = FakeBrowser {
        life,
        ..FakeBrowser::default()
    };
    let moves = browser.moves.clone();
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    engine.fetch(&ctx(kind)).await.unwrap();
    moves.lock().unwrap().clone()
}

#[tokio::test(start_paused = true)]
async fn a_hand_moves_over_a_check_waited_out_and_over_no_other_page() {
    let life = Life(vec![
        (0, Step::Html(challenge())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(5)),
        (1_500, Step::Event(PageEvent::NavigationStarted)),
        (1_600, commit("https://a.example/")),
        (1_600, Step::Html(article())),
        (1_650, parsed()),
        (1_650, rest(40)),
        (1_660, rest(40)),
    ]);
    let moves = hand_moved(SESSION_STEP, life).await;
    // Glides of three moves, 100 to 400 ms apart, from its look at 10 ms
    // until the page went on.
    assert!(moves.len() >= 3 * 3, "{moves:?}");
    assert!(
        moves.iter().all(|&documents| documents == 1),
        "on the check's document alone: {moves:?}"
    );
    assert!(hand_moved(TASK_STEP, Life::whole()).await.is_empty());
    assert!(hand_moved(SESSION_STEP, Life::whole()).await.is_empty());
}

/// A check its document's reply alone shows is waited out from the
/// document's commit, by the one decision a parsed page's is: its script
/// holds the parse back past the check's time, so no look at the parsed
/// page can find it, and the hand moves over it all the check's time,
/// counted from the commit (2026-12-08: logic fix).
#[tokio::test(start_paused = true)]
async fn a_hand_moves_over_a_check_its_reply_shows_before_its_document_parses() {
    let rules = "
- id: kept-back
  means: challenged
  check: passes-by-itself
  when:
    - status: 429
";
    let judge = crate::judge::judges::layered(&[("rules.yaml", rules)]);
    let check = Duration::from_millis(judge.set().ready().check_ms);
    let parses_at = u64::try_from((check + ms(1_000)).as_millis()).unwrap();
    let browser = FakeBrowser {
        life: Life(vec![
            (0, Step::Html(challenge())),
            (0, commit("https://a.example/")),
            (parses_at, parsed()),
        ]),
        status: 429,
        ..FakeBrowser::default()
    };
    let moves = browser.moves.clone();
    let engine = engine_with(browser, judge, 0);
    let started = Instant::now();
    let page = engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
    assert_eq!(
        started.elapsed(),
        check,
        "the check's time, from its commit"
    );
    let judgement = page.judged.and_then(|judged| judged.held.judgement);
    assert_eq!(judgement.map(|j| j.rule), Some("kept-back".to_string()));
    let moves = moves.lock().unwrap().clone();
    // Glides of three moves, 100 to 400 ms apart, over the check's 8 s.
    assert!(moves.len() >= 3 * 20, "{moves:?}");
    assert!(moves.iter().all(|&documents| documents == 1), "{moves:?}");
}

#[tokio::test(start_paused = true)]
async fn an_earn_waits_for_nothing_beyond_the_session() {
    let life = Life(vec![
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (
            5,
            sent("s", "https://a.example/never.js", RequestKind::Script),
        ),
        (40, parsed()),
        (40, rest(40)),
    ]);
    let (took, actions, _) = fetch_living(SESSION_STEP, life).await;
    assert_eq!(took, ms(40), "the let-in document parsed, its cookies set");
    assert_eq!(actions, 0, "no actions");
}

#[tokio::test(start_paused = true)]
async fn a_challenge_that_does_not_clear_is_given_the_checks_time() {
    let life = Life(vec![
        (0, Step::Html(challenge())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(5)),
    ]);
    let (took, _, noted) = fetch_living(TASK_STEP, life).await;
    assert_eq!(took, ms(10) + check_time(), "from the look that found it");
    assert_eq!(noted.verdict().and_then(|v| v.means), Some(Means::Challenged));
}

/// A unit that never sees what it acts on: it gives up at its deadline.
struct GivesUp;

#[async_trait]
impl crate::actions::Solver for GivesUp {
    async fn solve(
        &self,
        _: &mut dyn crate::actions::Page,
        check: &str,
        _: Option<&str>,
        _: crate::actions::Given<'_>,
        deadline: Instant,
    ) -> Result<(), nr_shared::model::Failure> {
        tokio::time::sleep_until(deadline).await;
        Err(nr_shared::model::Failure::new(
            FailureReason::Timeout,
            format!("{check}: gave up"),
        ))
    }
}

#[tokio::test(start_paused = true)]
async fn a_unit_still_acting_ends_the_step_as_challenged_by_the_checks_time() {
    let life = Life(vec![
        (0, Step::Html(challenge())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(5)),
    ]);
    let browser = FakeBrowser {
        life,
        ..FakeBrowser::default()
    };
    let engine = HeavyEngine::new(sizes(8), move |_| browser)
        .with_solvers(crate::actions::Solvers::none().with(&["passes-by-itself"], GivesUp));
    let engine = Equipped::new(
        engine,
        crate::judge::judges::base(),
        crate::actions::Programs::default(),
    );
    let ctx = ctx(TASK_STEP);
    let started = Instant::now();
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(
        started.elapsed(),
        ms(10) + check_time(),
        "the unit has the check's time, and the step ends as it runs out"
    );
    assert_eq!(
        ctx.notes.noted().verdict().and_then(|v| v.means),
        Some(Means::Challenged)
    );
}

/// A unit that acts at once and counts its turns; the check clears as the
/// page's life says.
struct Counts(Arc<AtomicUsize>);

#[async_trait]
impl crate::actions::Solver for Counts {
    async fn solve(
        &self,
        _: &mut dyn crate::actions::Page,
        _: &str,
        _: Option<&str>,
        _: crate::actions::Given<'_>,
        _: Instant,
    ) -> Result<(), nr_shared::model::Failure> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn an_earn_hands_its_check_to_the_solver_unit_and_runs_no_request_actions() {
    let life = Life(vec![
        (0, Step::Html(challenge())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(5)),
        (1_500, Step::Event(PageEvent::NavigationStarted)),
        (1_600, commit("https://a.example/")),
        (1_600, Step::Html(article())),
        (1_650, parsed()),
        (1_650, rest(40)),
    ]);
    let actions = Arc::new(AtomicUsize::new(0));
    let browser = FakeBrowser {
        actions: actions.clone(),
        life,
        ..FakeBrowser::default()
    };
    let solved = Arc::new(AtomicUsize::new(0));
    let engine = HeavyEngine::new(sizes(8), move |_| browser).with_solvers(
        crate::actions::Solvers::none().with(&["passes-by-itself"], Counts(solved.clone())),
    );
    let engine = Equipped::new(
        engine,
        crate::judge::judges::base(),
        crate::actions::Programs::default(),
    );
    let ctx = ctx(SESSION_STEP);
    let started = Instant::now();
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(solved.load(Ordering::SeqCst), 1, "the unit acted once");
    assert_eq!(actions.load(Ordering::SeqCst), 0, "no request actions");
    assert_eq!(
        started.elapsed(),
        ms(1_650),
        "it ends at the let-in document's parse"
    );
    assert_eq!(ctx.notes.noted().verdict().and_then(|v| v.rule), None);
}

/// A unit that acts at once, noting the deadline it was given; it asks an
/// outside service when `asks`. The check clears as the page's life says.
struct Asks {
    asks: bool,
    deadlines: Arc<Mutex<Vec<Instant>>>,
}

#[async_trait]
impl crate::actions::Solver for Asks {
    async fn solve(
        &self,
        _: &mut dyn crate::actions::Page,
        _: &str,
        _: Option<&str>,
        _: crate::actions::Given<'_>,
        deadline: Instant,
    ) -> Result<(), nr_shared::model::Failure> {
        self.deadlines.lock().unwrap().push(deadline);
        Ok(())
    }

    fn asks_outside(&self) -> bool {
        self.asks
    }
}

/// A check that clears by itself 30 s after its document came, well past
/// the page's time to become ready.
fn clears_late() -> Life {
    Life(vec![
        (0, Step::Html(challenge())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(5)),
        (30_000, Step::Event(PageEvent::NavigationStarted)),
        (30_100, commit("https://a.example/")),
        (30_100, Step::Html(article())),
        (30_150, parsed()),
        (30_150, rest(40)),
    ])
}

/// A session step on a page living [`clears_late`], which may ask an outside
/// service when `may_ask`, by an engine whose one unit for its check asks
/// one when `asks`: how long it took, the deadlines the unit was given,
/// the step's deadline and what the page was last judged.
async fn captured_late(
    may_ask: bool,
    asks: bool,
) -> (Duration, Vec<Instant>, Instant, Option<Means>) {
    let browser = FakeBrowser {
        life: clears_late(),
        ..FakeBrowser::default()
    };
    let deadlines = Arc::new(Mutex::new(Vec::new()));
    let engine = HeavyEngine::new(sizes(8), move |_| browser).with_solvers(
        crate::actions::Solvers::none().with(
            &["passes-by-itself"],
            Asks {
                asks,
                deadlines: deadlines.clone(),
            },
        ),
    );
    let engine = Equipped::new(
        engine,
        crate::judge::judges::base(),
        crate::actions::Programs::default(),
    );
    let mut ctx = ctx(SESSION_STEP);
    ctx.job.may_ask_outside = may_ask;
    let started = Instant::now();
    engine.fetch(&ctx).await.unwrap();
    let given = deadlines.lock().unwrap().clone();
    (
        started.elapsed(),
        given,
        ctx.deadline,
        ctx.notes.noted().verdict().and_then(|v| v.means),
    )
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_asks_a_service_and_its_document_have_the_steps_deadline() {
    // A unit that asks none: it has the page's time, within the check's,
    // and so has the document it worked on; the check that clears later is
    // not waited for.
    let (took, given, step, means) = captured_late(true, false).await;
    let started = step - Duration::from_secs(60);
    assert_eq!(given, [started + ms(10) + cap()], "the page's time");
    assert_eq!(took, ms(10) + check_time(), "the check's time from its look");
    assert_eq!(means, Some(Means::Challenged));
    // One that asks one, on a step that may ask: the step's deadline (but
    // the time to read the page), and the document it worked on has the
    // step's deadline to become ready, so the check clears in it.
    let (took, given, step, means) = captured_late(true, true).await;
    assert_eq!(given, [step - Duration::from_secs(1)], "the step's time");
    assert_eq!(took, ms(30_150), "in at the let-in document's parse");
    assert_ne!(means, Some(Means::Challenged));
    // On a step that may not ask, it never acts: the page keeps its time.
    let (took, given, _, means) = captured_late(false, true).await;
    assert!(given.is_empty(), "never given");
    assert_eq!(took, ms(10) + check_time());
    assert_eq!(means, Some(Means::Challenged));
}

/// A unit that asks an outside service and fails for its reason.
struct Fails(FailureReason);

#[async_trait]
impl crate::actions::Solver for Fails {
    async fn solve(
        &self,
        _: &mut dyn crate::actions::Page,
        check: &str,
        _: Option<&str>,
        _: crate::actions::Given<'_>,
        _: Instant,
    ) -> Result<(), nr_shared::model::Failure> {
        Err(nr_shared::model::Failure::new(
            self.0,
            format!("{check}: the service said no"),
        ))
    }

    fn asks_outside(&self) -> bool {
        true
    }
}

#[tokio::test(start_paused = true)]
async fn a_service_units_failure_that_is_not_the_sites_is_the_steps() {
    for reason in [FailureReason::Unavailable, FailureReason::ProxyUnavailable] {
        let browser = FakeBrowser {
            life: clears_late(),
            ..FakeBrowser::default()
        };
        let engine = HeavyEngine::new(sizes(8), move |_| browser).with_solvers(
            crate::actions::Solvers::none().with(&["passes-by-itself"], Fails(reason)),
        );
        let engine = Equipped::new(
            engine,
            crate::judge::judges::base(),
            crate::actions::Programs::default(),
        );
        let mut ctx = ctx(SESSION_STEP);
        ctx.job.may_ask_outside = true;
        let failed = failure(engine.fetch(&ctx).await.map(drop));
        assert_eq!(failed.reason, reason, "{failed:?}");
        assert!(failed.message.contains("the service said no"), "{failed:?}");
    }
}

/// A unit with a document script, which notes in `log` when it acts and
/// when it is told to let go what it holds (it holds nothing).
struct Holds(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl crate::actions::Solver for Holds {
    async fn solve(
        &self,
        _: &mut dyn crate::actions::Page,
        _: &str,
        _: Option<&str>,
        _: crate::actions::Given<'_>,
        _: Instant,
    ) -> Result<(), nr_shared::model::Failure> {
        self.0.lock().unwrap().push("solved".into());
        Ok(())
    }

    fn document_script(&self) -> Option<&'static str> {
        Some("/* holds */")
    }

    async fn let_go(&self, _: &dyn crate::actions::Page) -> bool {
        self.0.lock().unwrap().push("let go".into());
        false
    }
}

/// What a fetch living `life` by an engine with the unit [`Holds`] for
/// `passes-by-itself` set up and did, in turn.
async fn held(life: Life) -> Vec<String> {
    let browser = FakeBrowser {
        life,
        ..FakeBrowser::default()
    };
    let log = browser.set_up.clone();
    let engine = HeavyEngine::new(sizes(8), move |_| browser).with_solvers(
        crate::actions::Solvers::none().with(&["passes-by-itself"], Holds(log.clone())),
    );
    let engine = Equipped::new(
        engine,
        crate::judge::judges::base(),
        crate::actions::Programs::default(),
    );
    engine.fetch(&ctx(TASK_STEP)).await.unwrap();
    log.lock().unwrap().clone()
}

#[tokio::test(start_paused = true)]
async fn a_units_document_script_is_in_the_page_before_it_goes_and_what_it_holds_goes_on() {
    let done = held(Life::whole()).await;
    assert_eq!(done[..2], ["script /* holds */", "goto https://a.example/"]);
    assert!(
        done[2..].iter().all(|d| d == "let go") && done.len() >= 4,
        "let go as the page is judged and after the request's action: {done:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn what_a_unit_holds_of_its_check_stays_until_it_acted() {
    let done = held(Life(vec![
        (0, Step::Html(challenge())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(40)),
        (1_500, Step::Event(PageEvent::NavigationStarted)),
        (1_600, commit("https://a.example/")),
        (1_600, Step::Html(article())),
        (1_650, parsed()),
        (1_650, rest(40)),
        (1_650, loaded()),
        (1_660, rest(40)),
    ]))
    .await;
    let solved = done.iter().position(|d| d == "solved").expect("it acted");
    assert_eq!(done[2], "solved", "nothing let go before: {done:?}");
    assert!(done[solved + 1..].iter().any(|d| d == "let go"), "{done:?}");
}

#[tokio::test(start_paused = true)]
async fn a_unit_that_gives_up_leaves_the_check_to_the_next_unit_for_it() {
    let solved = Arc::new(AtomicUsize::new(0));
    let browser = FakeBrowser {
        life: Life(vec![
            (0, Step::Html(challenge())),
            (0, commit("https://a.example/")),
            (10, parsed()),
            (10, rest(5)),
        ]),
        ..FakeBrowser::default()
    };
    let engine = HeavyEngine::new(sizes(8), move |_| browser).with_solvers(
        crate::actions::Solvers::none()
            .with(&["passes-by-itself"], GivesUp)
            .with(&["passes-by-itself"], Counts(solved.clone())),
    );
    let engine = Equipped::new(
        engine,
        crate::judge::judges::base(),
        crate::actions::Programs::default(),
    );
    let ctx = ctx(TASK_STEP);
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(solved.load(Ordering::SeqCst), 1, "the next unit acted once");
    assert_eq!(
        ctx.notes.noted().verdict().and_then(|v| v.means),
        Some(Means::Challenged)
    );
}

/// A session of the site's pool, as a step carries it.
fn session_ref() -> SessionRef {
    SessionRef {
        storage_key: "s/a".into(),
        scraper: nr_testing::kinds::heavy_a(),
        created_at_ms: 0,
        expires_at_ms: 3_600_000,
        proven: false,
    }
}

/// A user's step on a route in `state`.
fn routed(state: RouteState) -> FetchContext {
    let mut ctx = ctx(TASK_STEP);
    ctx.job.route = match state {
        RouteState::New => Route::New,
        RouteState::Session => Route::Session(session_ref()),
        RouteState::Warm => Route::Warm {
            instance: "heavy-a-1".into(),
        },
        RouteState::Cached => Route::Cached {
            step: ServedFrom {
                task_id: nr_shared::model::TaskId::nil(),
                step_id: 0,
                fetched_at_ms: 0,
            },
        },
    };
    ctx
}

#[tokio::test(start_paused = true)]
async fn only_a_warm_route_takes_a_parked_page() {
    let engine = engine_with(FakeBrowser::default(), no_rules(), 4);
    let mut page = engine.fetch(&ctx(TASK_STEP)).await.unwrap();
    page.release.take().unwrap().finish(true);
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(engine.warm().len(), 1);
    let session_step = ctx(SESSION_STEP);
    let _captured = engine.fetch(&session_step).await.unwrap();
    assert_eq!(engine.warm().len(), 1, "a session step: a page of its own");
    for state in [RouteState::New, RouteState::Session] {
        let step = routed(state);
        let _scraped = engine.fetch(&step).await.unwrap();
        assert_eq!(engine.warm().len(), 1, "{state:?}: a page of its own");
        assert_ne!(step.notes.noted().state, RouteState::Warm, "{state:?}");
    }
    let warm = routed(RouteState::Warm);
    let _scraped = engine.fetch(&warm).await.unwrap();
    assert_eq!(engine.warm().len(), 0, "a warm route takes it");
    assert_eq!(
        warm.notes.noted().state,
        RouteState::Warm,
        "and is told warm"
    );
}

#[tokio::test(start_paused = true)]
async fn a_step_that_fails_on_a_parked_page_fails_with_its_reason() {
    let browser = FakeBrowser::default();
    let stale = browser.stale.clone();
    let opened = browser.left_out.clone();
    let engine = engine_with(browser, no_rules(), 4);
    let mut page = engine.fetch(&ctx(TASK_STEP)).await.unwrap();
    page.release.take().unwrap().finish(true);
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(engine.warm().len(), 1);

    stale.store(true, Ordering::SeqCst);
    let before = opened.lock().unwrap().len();
    let failed = engine.fetch(&routed(RouteState::Warm)).await;
    let Err(err) = failed else {
        panic!("the step was served on a page of its own");
    };
    let err = nr_shared::error::chain(&err).to_string();
    assert!(err.contains("went stale"), "{err}");
    // The parked page prepared, and no fresh page opened.
    assert_eq!(opened.lock().unwrap().len(), before + 1);
    assert_eq!(
        engine.warm().len(),
        0,
        "the failed page is not parked again"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_that_served_its_step_is_parked() {
    let idled = Arc::new(AtomicUsize::new(0));
    let engine = engine_with(
        FakeBrowser {
            idled: idled.clone(),
            ..FakeBrowser::default()
        },
        no_rules(),
        4,
    );
    let mut page = engine.fetch(&ctx(TASK_STEP)).await.unwrap();
    page.release.take().unwrap().finish(true);
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(idled.load(Ordering::SeqCst), 1);
    assert_eq!(engine.warm().len(), 1);
}

/// A page holds its place among the open pages past its step, while the runtime is done with it,
/// until it is closed or parked.
#[tokio::test(start_paused = true)]
async fn a_page_holds_its_place_until_it_is_closed_or_parked() {
    let engine = engine_with(FakeBrowser::default(), no_rules(), 4);
    let pages = &engine.sizes.pages;
    let open = pages.free();
    let mut closed = engine.fetch(&ctx(TASK_STEP)).await.unwrap();
    let mut parked = engine.fetch(&ctx(TASK_STEP)).await.unwrap();
    assert_eq!(pages.free(), open - 2, "both still open");
    closed.release.take().unwrap().finish(false);
    assert_eq!(pages.free(), open - 1, "closed");
    parked.release.take().unwrap().finish(true);
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(engine.warm().len(), 1);
    assert_eq!(pages.free(), open, "parked");
}

/// A warm route with no page parked for it fails, and is never run on a
/// page of its own in its place.
#[tokio::test(start_paused = true)]
async fn a_warm_route_with_no_parked_page_fails_and_opens_none() {
    let browser = FakeBrowser::default();
    let opened = browser.left_out.clone();
    let engine = engine_with(browser, no_rules(), 4);
    let failed = engine.fetch(&routed(RouteState::Warm)).await.map(drop);
    assert_eq!(failure(failed).reason, FailureReason::NoParkedPage);
    assert!(opened.lock().unwrap().is_empty(), "no page opened");
}

/// A page that carried a session is closed once it served its step, never
/// parked for a warm route.
#[tokio::test(start_paused = true)]
async fn a_page_that_carried_a_session_is_never_parked() {
    let idled = Arc::new(AtomicUsize::new(0));
    let engine = engine_with(
        FakeBrowser {
            idled: idled.clone(),
            storage_report: Some(serde_json::json!(["https://a.example", {"failed": []}])),
            ..FakeBrowser::default()
        },
        no_rules(),
        4,
    );
    let mut ctx = routed(RouteState::Session);
    ctx.job.capture_session = false;
    ctx.session = Some(session_with_storage());
    let mut page = engine.fetch(&ctx).await.unwrap();
    page.release.take().unwrap().finish(true);
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(idled.load(Ordering::SeqCst), 0, "closed, not idled");
    assert_eq!(engine.warm().len(), 0);
}

/// The whole document of a page handed over.
async fn document(page: &mut FetchedPage) -> Vec<u8> {
    use futures::StreamExt;
    let held = page.judged.take().map_or_else(
        || crate::judge::Held {
            chunks: Vec::new(),
            ended: false,
            judgement: None,
        },
        |judged| judged.held,
    );
    let rest = std::mem::replace(&mut page.body, futures::stream::empty().boxed());
    crate::engine::whole(held, rest)
        .await
        .unwrap_or_else(|_| panic!("body error"))
        .to_vec()
}

/// A step for the page with nothing to do on it.
fn plain() -> FetchContext {
    let mut ctx = ctx(TASK_STEP);
    ctx.job.actions.clear();
    ctx
}

#[tokio::test(start_paused = true)]
async fn a_page_goes_on_with_the_judgement_of_its_last_look() {
    let life = Life(vec![
        (0, Step::Html(article())),
        (20, commit("https://a.example/")),
        (60, parsed()),
        (60, rest(40)),
        (61, rest(40)),
    ]);
    let judge = crate::judge::judges::base();
    let engine = engine_with(
        FakeBrowser {
            life,
            ..FakeBrowser::default()
        },
        judge.clone(),
        0,
    );
    let mut page = engine.fetch(&plain()).await.unwrap();
    // The live page was looked at when its document was parsed and when
    // it was at rest, each a judging of what it showed then. The last one
    // goes on with the page, all of it held: whoever takes the page has no
    // need to judge it.
    let judged = page.judged.as_ref().expect("handed on judged");
    assert_eq!(
        (judged.held.judgement.as_ref(), judged.held.ended),
        (None, true)
    );
    assert_eq!(judged.held.bytes(), article().len());
    assert_eq!(document(&mut page).await, article().as_bytes());
}

/// A page the site answers a `404` with, saying so.
fn not_found() -> Life {
    let html = "<html><head><title>Page not found</title></head><body><main>\
                <h1>Page not found</h1><p>There is nothing at this address.</p></main></body></html>";
    Life(vec![
        (0, Step::Html(html.to_string())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(5)),
    ])
}

#[tokio::test(start_paused = true)]
async fn the_sites_own_404_goes_on_as_a_page_to_deliver() {
    let pictures = Arc::new(AtomicUsize::new(0));
    let browser = |life| FakeBrowser {
        life,
        status: 404,
        pictures: Some(pictures.clone()),
        ..FakeBrowser::default()
    };
    let engine = engine_with(browser(not_found()), crate::judge::judges::base(), 0);
    let mut ctx = plain();
    ctx.files = vec![nr_testing::formats::PICTURE.format];
    let started = Instant::now();
    let mut page = engine.fetch(&ctx).await.unwrap();
    assert_eq!(
        started.elapsed(),
        ms(10),
        "not waited for: it is no page still loading"
    );
    let judgement = page
        .judged
        .as_ref()
        .unwrap()
        .held
        .judgement
        .clone()
        .unwrap();
    assert_eq!((page.status, judgement.means), (404, Means::NotFound));
    assert_eq!(
        page.files.len(),
        1,
        "what the browser makes of a page delivered"
    );
    assert!(!document(&mut page).await.is_empty());
}

/// The step's own document, which the site answered with `failed`'s status
/// and no body: the browser fails its request for that reply alone and
/// commits its own error page in its place, which its navigation returns
/// at, as Chrome tells it (measured 2026-12-08 on Chrome 158: the
/// document's `Network.loadingFailed` with
/// `net::ERR_HTTP_RESPONSE_CODE_FAILURE`, then the error page's commit).
fn first_document_failed(failed: Failed) -> Life {
    Life(vec![
        (
            5,
            Step::Event(PageEvent::DocumentFailed(
                crate::engine::live::DocumentFailure {
                    url: "https://a.example/".into(),
                    status: failed.status,
                    error: failed.error.into(),
                    bodyless: failed.bodyless,
                },
            )),
        ),
        (
            16,
            Step::Event(PageEvent::Committed {
                url: "chrome-error://chromewebdata/".into(),
                error_page: true,
            }),
        ),
    ])
}

/// Fetch the step's own document, which `failed`, the site's reply to it
/// coming with `status`: how long it took, how it ended and what was noted.
async fn fetch_first_failed(
    status: u16,
    failed: Failed,
) -> (Duration, ScrapeError, crate::interfaces::Noted) {
    let pictures = Arc::new(AtomicUsize::new(0));
    let engine = engine_with(
        FakeBrowser {
            life: first_document_failed(failed),
            status,
            pictures: Some(pictures.clone()),
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        0,
    );
    let mut ctx = plain();
    ctx.files = vec![nr_testing::formats::PICTURE.format];
    let started = Instant::now();
    let err = engine.fetch(&ctx).await.map(drop).unwrap_err();
    assert_eq!(pictures.load(Ordering::SeqCst), 0, "nothing made of it");
    (started.elapsed(), err, ctx.notes.noted())
}

/// The step's own document answered with an error status and no body is
/// the site's reply, read as a later document's is ([`ScrapeError::WentTo`]):
/// a refusal, a rate limit, an address that does not exist the request's,
/// as the reply's status says, at the error page's commit.
#[tokio::test(start_paused = true)]
async fn the_steps_own_document_with_no_page_is_the_sites_reply() {
    for (status, reason) in [
        (403, FailureReason::Blocked),
        (429, FailureReason::RateLimited),
        (404, FailureReason::NoSuchPage),
        (500, FailureReason::HttpStatus),
    ] {
        let (took, err, noted) = fetch_first_failed(status, Failed::bodyless(status)).await;
        assert_eq!(took, ms(16), "{status}: at the error page's commit");
        assert!(noted.document_came, "{status}: the site's reply came");
        assert!(matches!(err, ScrapeError::WentTo { .. }), "{err:?}");
        let failure = err.failure(crate::judge::outcome::Attempt::default());
        assert_eq!(failure.reason, reason, "{status}");
        assert_eq!(
            failure.message,
            format!(
                "the page went to a document its tool showed its own error page for: \
                 https://a.example/: answered {status}, net::ERR_HTTP_RESPONSE_CODE_FAILURE: \
                 http status {status}"
            )
        );
    }
    // A gateway error the proxy wrote is the way to the site breaking.
    let mut headers = HeaderMap::new();
    headers.insert("proxy-status", http::HeaderValue::from_static("error"));
    let (_, err, _) = fetch_first_failed(502, Failed::bodyless_with(502, headers)).await;
    assert_eq!(
        err.failure(through_a_proxy()).reason,
        FailureReason::Connect
    );
}

/// The step's own document that failed on its way, its error page
/// committed in its place, is what broke, as the browser's own error says,
/// the same as a later document's.
#[tokio::test(start_paused = true)]
async fn the_steps_own_document_that_failed_on_its_way_fails_with_the_browsers_error() {
    let (_, err, _) = fetch_first_failed(
        200,
        Failed::on_its_way(Some(200), "net::ERR_CONTENT_LENGTH_MISMATCH"),
    )
    .await;
    assert!(
        matches!(
            &err,
            ScrapeError::Network {
                kind: crate::interfaces::NetError::Protocol,
                ..
            }
        ),
        "{err:?}"
    );
}

/// A page whose document came and whose own data request the site sent to
/// a check, after one it refused outright.
fn own_data_sent_to_a_check() -> Life {
    Life(vec![
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (
            2,
            sent("r", "https://a.example/api/prices", RequestKind::Data),
        ),
        (3, replied("r", 403, &[])),
        (
            4,
            sent("d", "https://a.example/api/items", RequestKind::Data),
        ),
        (
            5,
            Step::Event(PageEvent::RequestRedirected {
                id: "d".into(),
                status: Some(302),
                headers: header_map(&[("location", "/captcha/verify?return=%2F")]),
            }),
        ),
        (
            5,
            sent(
                "d",
                "https://a.example/captcha/verify?return=%2F",
                RequestKind::Data,
            ),
        ),
        (6, ended("d")),
        (10, parsed()),
        (10, rest(40)),
        (20, rest(40)),
    ])
}

#[tokio::test(start_paused = true)]
async fn an_own_request_the_site_did_not_serve_reaches_the_judge_and_a_rule_of_it_decides() {
    let bodies = Arc::new(Bodies::default());
    let engine = engine_with(
        FakeBrowser {
            life: own_data_sent_to_a_check(),
            bodies: bodies.clone(),
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        0,
    );
    let ctx = ctx(TASK_STEP);
    let started = Instant::now();
    let page = engine.fetch(&ctx).await.unwrap();
    // Judged at its parse, and withheld: not waited for any longer.
    assert_eq!(started.elapsed(), ms(10));
    let judgement = page
        .judged
        .as_ref()
        .unwrap()
        .held
        .judgement
        .clone()
        .unwrap();
    assert_eq!(
        (judgement.rule.as_str(), judgement.means),
        ("check-address-own-request", Means::Blocked)
    );
    assert_eq!(
        ctx.notes.noted().verdict().and_then(|v| v.rule).as_deref(),
        Some("check-address-own-request")
    );
    // No rule of the set reads an own request's body: none is asked for.
    assert!(bodies.asked.lock().unwrap().is_empty());

    // A session step waits only for the session: its page is not judged by its
    // own requests.
    let engine = engine_with(
        FakeBrowser {
            life: own_data_sent_to_a_check(),
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        0,
    );
    let ctx = self::ctx(SESSION_STEP);
    let page = engine.fetch(&ctx).await.unwrap();
    assert_eq!(page.judged.as_ref().unwrap().held.judgement, None);
}

#[tokio::test(start_paused = true)]
async fn the_body_of_an_own_requests_reply_is_asked_of_the_page_when_a_rule_reads_one() {
    let rules = r#"
- id: own-data-refused-with-a-reason
  means: blocked
  of: own-request
  when:
    - status: 403
    - header: { name: x-refused }
    - body: { matches: '"refused"\s*:\s*true' }
"#;
    let life = Life(vec![
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (
            2,
            sent("d", "https://a.example/api/items", RequestKind::Data),
        ),
        (3, replied("d", 403, &[("x-refused", "1")])),
        (
            4,
            sent("o", "https://a.example/api/prices", RequestKind::Data),
        ),
        (5, replied("o", 403, &[])),
        (
            6,
            sent("s", "https://a.example/late.js", RequestKind::Script),
        ),
        (10, parsed()),
        (10, rest(40)),
        (20, rest(40)),
        (30, ended("s")),
        (40, rest(40)),
    ]);
    let bodies = |held: &[(&'static str, &'static str)]| {
        Arc::new(Bodies {
            held: held.iter().copied().collect(),
            asked: Mutex::default(),
        })
    };
    let fetch = |bodies: Arc<Bodies>| {
        let engine = engine_with(
            FakeBrowser {
                life: life.clone(),
                bodies,
                ..FakeBrowser::default()
            },
            crate::judge::judges::layered(&[("rules.yaml", rules)]),
            0,
        );
        async move {
            let ctx = ctx(TASK_STEP);
            let page = engine.fetch(&ctx).await?;
            let judgement = page.judged.as_ref().unwrap().held.judgement.clone();
            Ok::<_, ScrapeError>(judgement.map(|j| j.rule))
        }
    };
    let held = bodies(&[("d", r#"{"refused": true}"#), ("o", r#"{"error": 1}"#)]);
    let rule = fetch(held.clone()).await.unwrap();
    assert_eq!(rule.as_deref(), Some("own-data-refused-with-a-reason"));
    assert_eq!(*held.asked.lock().unwrap(), ["d", "o"]);

    // A page that no longer holds the bodies: the first asked for fails
    // the read, and the step with it, never judged without it.
    let gone = bodies(&[]);
    let failed = fetch(gone.clone()).await;
    assert!(
        matches!(&failed, Err(err) if nr_shared::error::chain(err).to_string().contains("reply body: not held")),
        "{failed:?}"
    );
    assert_eq!(*gone.asked.lock().unwrap(), ["d"]);
}

/// The document a page goes to.
fn another_article() -> String {
    article().replace("An article", "Another article")
}

/// The page goes to another document as it is read, before the read
/// answers.
fn answering() -> Moves {
    Moves::Answering("https://a.example/next", another_article())
}

/// A page whole at once on its first document, which goes to another as
/// `read` of it is read (`moves`) once it is at rest (not as it is read
/// at its parse), and whole again on that one, parsed and at rest at 10
/// ms. A read that does not tell the new document's commit leaves it to
/// the page's life, at 5 ms.
fn moving(read: Read, moves: Moves) -> Life {
    let told = matches!(moves, Moves::Answering(..));
    let mut life = vec![(1, Step::Moves(read, moves))];
    life.extend(Life::whole().0);
    if !told {
        life.push((5, sets_off()));
        life.push((5, commit("https://a.example/next")));
        life.push((5, Step::Html(another_article())));
    }
    life.extend([(10, parsed()), (10, rest(40)), (11, rest(40))]);
    life.sort_by_key(|(at, _)| *at);
    Life(life)
}

/// What a step with an action and a picture of the page hands over, on a
/// page living `life`: its document, the pictures made and the actions
/// run.
async fn handed_over(life: Life) -> (Vec<u8>, usize, usize) {
    let (actions, pictures) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let engine = engine_with(
        FakeBrowser {
            actions: actions.clone(),
            life,
            pictures: Some(pictures.clone()),
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        0,
    );
    let mut ctx = ctx(TASK_STEP);
    ctx.files = vec![nr_testing::formats::PICTURE.format];
    let mut page = engine.fetch(&ctx).await.unwrap();
    assert_eq!(page.files.len(), 1);
    (
        document(&mut page).await,
        pictures.load(Ordering::SeqCst),
        actions.load(Ordering::SeqCst),
    )
}

#[tokio::test(start_paused = true)]
async fn a_page_whose_document_goes_away_under_its_read_is_taken_on_the_next_once_ready() {
    // The read fails before the commit is told: the page is held until
    // it is, and the new document taken once it is ready.
    let life = moving(Read::Document, Moves::Failing);
    let (html, pictures, actions) = handed_over(life).await;
    assert_eq!(html, another_article().as_bytes());
    assert_eq!((pictures, actions), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn a_page_that_went_to_another_document_before_its_read_answered_is_read_again() {
    let life = moving(Read::Document, answering());
    let (html, pictures, actions) = handed_over(life).await;
    assert_eq!(html, another_article().as_bytes());
    assert_eq!((pictures, actions), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn a_page_that_moves_while_it_is_handed_over_hands_over_its_new_document() {
    let life = moving(Read::Picture, answering());
    let (html, pictures, actions) = handed_over(life).await;
    assert_eq!(html, another_article().as_bytes());
    assert_eq!(pictures, 2, "the picture taken again, of the new document");
    assert_eq!(actions, 1, "the step's actions run once");
}

/// The article with a frame read into it.
fn framed() -> String {
    article().replace(
        "</main>",
        r#"<iframe srcdoc="<p>Read our reviews</p>"></iframe></main>"#,
    )
}

/// [`Life::whole`] with frames read into its document.
fn whole_framed() -> Life {
    let mut life = vec![(0, Step::Framed(framed()))];
    life.extend(Life::whole().0);
    Life(life)
}

#[tokio::test(start_paused = true)]
async fn a_users_page_is_handed_over_with_its_frames_read_into_it() {
    let browser = FakeBrowser {
        life: whole_framed(),
        ..FakeBrowser::default()
    };
    let frames_read = browser.frames_read.clone();
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    let mut page = engine.fetch(&plain()).await.unwrap();
    // Its own document alone was judged; it goes on with its frames read
    // into it, within the traffic its step was given.
    let judged = page.judged.as_ref().expect("handed on judged");
    assert_eq!(judged.held.judgement.as_ref(), None);
    assert_eq!(document(&mut page).await, framed().as_bytes());
    let given = usize::try_from(nr_shared::tasks::TRAFFIC_LIMIT_BYTES).unwrap();
    assert_eq!(*frames_read.lock().unwrap(), vec![given]);
}

#[tokio::test(start_paused = true)]
async fn an_earns_page_is_not_read_with_its_frames() {
    let browser = FakeBrowser {
        life: whole_framed(),
        ..FakeBrowser::default()
    };
    let frames_read = browser.frames_read.clone();
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    let mut page = engine.fetch(&ctx(SESSION_STEP)).await.unwrap();
    assert!(frames_read.lock().unwrap().is_empty());
    assert_eq!(document(&mut page).await, article().as_bytes());
}

#[tokio::test(start_paused = true)]
async fn a_page_that_moves_under_its_frames_read_hands_over_its_new_document() {
    let mut life = moving(Read::Frames, answering());
    life.0.insert(0, (0, Step::Framed(framed())));
    let (html, pictures, actions) = handed_over(life).await;
    assert_eq!(html, another_article().as_bytes());
    assert_eq!((pictures, actions), (1, 1));
}

#[tokio::test(start_paused = true)]
async fn a_page_that_moves_as_its_steps_time_runs_out_fails_as_a_timeout() {
    let mut life = never_ready();
    life.0
        .push((1_000, Step::Moves(Read::Document, answering())));
    let engine = engine_with(
        FakeBrowser {
            life,
            ..FakeBrowser::default()
        },
        crate::judge::judges::base(),
        0,
    );
    let mut ctx = ctx(TASK_STEP);
    ctx.deadline = Instant::now() + ms(3_000);
    let started = Instant::now();
    let f = failure(engine.fetch(&ctx).await.map(drop));
    assert_eq!(started.elapsed(), ms(3_000) - ready::READ_TIME);
    assert_eq!(f.reason, FailureReason::Timeout);
    assert_eq!(
        f.message,
        "the page went to another document as its step's time ran out"
    );
}

/// What was done to the window of a browser's pages, each turn of the
/// wheel in one way after another told once, where it took the window.
fn walked(scrolls: &Mutex<Vec<String>>) -> Vec<String> {
    let mut told: Vec<String> = Vec::new();
    for done in scrolls.lock().unwrap().iter() {
        let way = |s: &str| s.rsplit_once(" to ").map(|(way, _)| way.to_string());
        match told.last_mut() {
            Some(last) if done.starts_with("wheel") && way(last) == way(done) => {
                *last = done.clone();
            }
            _ => told.push(done.clone()),
        }
    }
    told
}

/// A browser whose pages' documents are 10,000 px high and make a picture,
/// living `life`.
fn tall(life: Life) -> (FakeBrowser, Arc<Mutex<Vec<String>>>) {
    let scrolls = Arc::new(Mutex::new(Vec::new()));
    let browser = FakeBrowser {
        life,
        height: 10_000.0,
        scrolls: scrolls.clone(),
        pictures: Some(Arc::default()),
        ..FakeBrowser::default()
    };
    (browser, scrolls)
}

#[tokio::test(start_paused = true)]
async fn a_page_given_no_actions_is_walked_eight_screens_before_it_is_handed_over() {
    let (browser, scrolls) = tall(Life::whole());
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    let mut ctx = plain();
    ctx.files = vec![nr_testing::formats::PICTURE.format];
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(
        walked(&scrolls),
        ["wheel down to 4800", "picture at 4800"],
        "eight screens of 600, the picture made after"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_given_actions_or_earned_is_not_walked() {
    let (browser, scrolls) = tall(Life::whole());
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    let mut ctx = ctx(TASK_STEP);
    ctx.files = vec![nr_testing::formats::PICTURE.format];
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(
        walked(&scrolls),
        ["picture at 0"],
        "its actions press a key"
    );

    let (browser, scrolls) = tall(Life::whole());
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    let mut ctx = plain();
    (ctx.job.delivers, ctx.job.loads) = SESSION_STEP;
    engine.fetch(&ctx).await.unwrap();
    assert!(walked(&scrolls).is_empty());
}

/// A unit that records that it acted, and where the window stood.
struct Notes(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl crate::actions::Solver for Notes {
    async fn solve(
        &self,
        _: &mut dyn crate::actions::Page,
        _: &str,
        _: Option<&str>,
        _: crate::actions::Given<'_>,
        _: Instant,
    ) -> Result<(), nr_shared::model::Failure> {
        self.0.lock().unwrap().push("solved".into());
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn a_walk_is_taken_back_before_a_check_is_answered_and_each_document_walked() {
    // Whole at once, a check over it as it is walked; once the check is
    // answered the page goes to the document it lets in.
    let mut life = Life::whole().0;
    life.extend([
        (100, Step::Html(challenge())),
        (1_500, Step::Event(PageEvent::NavigationStarted)),
        (1_600, commit("https://a.example/")),
        (1_600, Step::Html(article())),
        (1_650, parsed()),
        (1_650, rest(40)),
        (1_660, rest(40)),
    ]);
    let (browser, scrolls) = tall(Life(life));
    let engine = HeavyEngine::new(sizes(8), move |_| browser).with_solvers(
        crate::actions::Solvers::none().with(&["passes-by-itself"], Notes(scrolls.clone())),
    );
    let engine = Equipped::new(
        engine,
        crate::judge::judges::base(),
        crate::actions::Programs::default(),
    );
    let mut ctx = plain();
    ctx.files = vec![nr_testing::formats::PICTURE.format];
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(
        walked(&scrolls),
        [
            "wheel down to 4800",
            "wheel up to 0",
            "solved",
            "wheel down to 4800",
            "picture at 4800",
        ]
    );
    assert_eq!(ctx.notes.noted().verdict().and_then(|v| v.rule), None);
}

/// A whole page whose loaders stand as `loaders` from the start.
fn standing(loaders: Loaders) -> Life {
    let mut life = Life::whole().0;
    life.insert(0, (0, Step::Loaders(loaders)));
    Life(life)
}

/// What a page given no actions had done to its window, `browser` its
/// browser and `scrolls` what it records.
async fn walked_plain(browser: FakeBrowser, scrolls: &Mutex<Vec<String>>) -> Vec<String> {
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    engine.fetch(&plain()).await.unwrap();
    walked(scrolls)
}

#[tokio::test(start_paused = true)]
async fn a_walk_goes_on_to_the_loaders_standing_below_its_screens() {
    let (browser, scrolls) = tall(standing(Loaders {
        below: Some((6_500.0, 7_000.0)),
        ..Loaders::default()
    }));
    assert_eq!(
        walked_plain(browser, &scrolls).await,
        ["wheel down to 6000"],
        "two screens past its eight, then one past the highest one's top that brought nothing"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_at_rest_has_the_loaders_in_its_view_brought_back() {
    let (browser, scrolls) = tall(standing(Loaders {
        in_view: 1,
        ..Loaders::default()
    }));
    assert_eq!(
        walked_plain(browser, &scrolls).await,
        [
            "wheel down to 4800",
            "wheel up to 3600",
            "wheel down to 4800",
            "brought back",
        ],
        "two screens away and back once it was at rest, and not again"
    );
}

/// A page its view shows whole, at rest with a loader in its view while
/// its own data request is on its way, older than the time a request is
/// given: the walk, which moved nothing, brings the loader back as it
/// stands, and the page, read anew, is held by it until its data came.
#[tokio::test(start_paused = true)]
async fn a_page_its_view_shows_whole_is_held_by_a_loader_brought_back_until_its_data_came() {
    let life = Life(vec![
        (
            0,
            Step::Loaders(Loaders {
                in_view: 1,
                ..Loaders::default()
            }),
        ),
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (
            5,
            sent("d", "https://a.example/api/items", RequestKind::Data),
        ),
        (10, parsed()),
        (10, rest(40)),
        (20, rest(40)),
        (3_000, ended("d")),
        (3_010, rest(60)),
        (3_020, rest(60)),
    ]);
    let scrolls = Arc::new(Mutex::new(Vec::new()));
    let browser = FakeBrowser {
        life,
        scrolls: scrolls.clone(),
        ..FakeBrowser::default()
    };
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    let ctx = plain();
    let started = Instant::now();
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(
        started.elapsed(),
        ms(3_100),
        "held until its data came and was read, and its main thread was idle \
         `after_work_ms` after"
    );
    assert_eq!(
        walked(&scrolls),
        ["brought back"],
        "as it stands, nothing scrolled"
    );
    assert_eq!(
        ctx.notes.noted().verdict().and_then(|v| v.rule),
        None,
        "whole"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_at_rest_is_looked_back_at_once() {
    let (browser, scrolls) = tall(standing(Loaders {
        above: Some(1_200.0),
        ..Loaders::default()
    }));
    assert_eq!(
        walked_plain(browser, &scrolls).await,
        ["wheel down to 4800", "wheel up to 1200"],
        "to the highest loader above, its top to the view's top"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_that_grew_after_its_walk_is_walked_on_once_at_rest() {
    // Walked to its end, 1,800 px high; a data request of its own, sent
    // as it is walked, holds it while it grows.
    let mut life = Life::whole().0;
    life.extend([
        (
            20,
            sent("d", "https://a.example/api/more", RequestKind::Data),
        ),
        (900, Step::Grows(10_000.0)),
        (1_000, ended("d")),
        (1_010, rest(60)),
        (1_020, rest(60)),
    ]);
    let scrolls = Arc::new(Mutex::new(Vec::new()));
    let browser = FakeBrowser {
        life: Life(life),
        height: 1_800.0,
        scrolls: scrolls.clone(),
        ..FakeBrowser::default()
    };
    assert_eq!(
        walked_plain(browser, &scrolls).await,
        ["wheel down to 1200", "grew to 10000", "wheel down to 4800"],
        "on to its eight screens from where it began"
    );
}

/// A walk cut short by the page's time leaves the page as it is, at rest:
/// it is judged so and handed over, walked no more.
#[tokio::test(start_paused = true)]
async fn a_page_at_rest_once_its_walk_ran_out_of_its_time_is_handed_over() {
    let mut life = Life::whole().0;
    life.insert(0, (0, Step::Unseen));
    let (browser, scrolls) = tall(Life(life));
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    let ctx = plain();
    let started = Instant::now();
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(
        started.elapsed(),
        cap(),
        "the walk down, its sight unanswered, cut at the page's time, and the page taken then"
    );
    assert_eq!(walked(&scrolls), ["wheel down to 4800"]);
    assert_eq!(
        ctx.notes.noted().verdict().and_then(|v| v.rule),
        None,
        "whole"
    );
}

/// A reply the browser shows with its own bytes, or does not show as a page, is the step's
/// document come, as a page's is, though nothing waits for it to be ready. One shown with its own
/// bytes, which nothing parses, is its document parsed once its body is read (owner, 2026-12-08);
/// one not shown as a page is never parsed, and its step ends as no page.
#[tokio::test(start_paused = true)]
async fn a_reply_that_is_no_page_is_the_steps_document_come() {
    for (named, kind, parsed) in [
        ("application/json", crate::content::Kind::Json, true),
        ("application/pdf", crate::content::Kind::Pdf, false),
    ] {
        let engine = engine_with(
            FakeBrowser {
                content_type: Some(named),
                ..FakeBrowser::default()
            },
            no_rules(),
            0,
        );
        let ctx = plain();
        let page = engine.fetch(&ctx).await.unwrap();
        assert_eq!(page.content.kind, kind, "{named}");
        let noted = ctx.notes.noted();
        assert!(noted.document_came, "{named}");
        assert_eq!(noted.document_parsed.is_some(), parsed, "{named}");
    }
}

/// A download (its navigation given up by the browser once its reply was recorded) is no page,
/// whatever type it came as: its tool did not show it.
#[tokio::test(start_paused = true)]
async fn a_download_is_handed_over_as_no_page() {
    let engine = engine_with(
        FakeBrowser {
            content_type: Some("application/octet-stream"),
            downloads: true,
            ..FakeBrowser::default()
        },
        no_rules(),
        0,
    );
    let ctx = plain();
    let page = engine.fetch(&ctx).await.unwrap();
    assert!(page.unshown, "its tool did not show it");
    let noted = ctx.notes.noted();
    assert!(noted.document_came && noted.document_parsed.is_none());
}

/// A browser's page is its document parsed at its first DOMContentLoaded (owner, 2026-12-08: what
/// tells a step late); a page whose document is never parsed never is, its commit come though.
#[tokio::test(start_paused = true)]
async fn a_browsers_page_is_its_document_parsed_at_its_dom_content_loaded() {
    let (_, _, noted) = fetch_living(TASK_STEP, Life::whole()).await;
    assert!(noted.document_came && noted.document_parsed.is_some());
    let unparsed = Life(vec![
        (0, Step::Html(article())),
        (0, commit("https://a.example/")),
        (
            5,
            sent("d", "https://a.example/api/never", RequestKind::Data),
        ),
    ]);
    let (_, _, _, noted) = try_living(TASK_STEP, unparsed).await;
    assert!(noted.document_came && noted.document_parsed.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_page_given_actions_is_not_brought_back_or_looked_back_at() {
    let (browser, scrolls) = tall(standing(Loaders {
        in_view: 1,
        above: Some(0.0),
        below: Some((100.0, 9_000.0)),
    }));
    let engine = engine_with(browser, crate::judge::judges::base(), 0);
    engine.fetch(&ctx(TASK_STEP)).await.unwrap();
    assert!(walked(&scrolls).is_empty(), "its actions press a key");
}

/// A check drawn in a frame of the page (its element's address the
/// check's), and its vendor's refusal, read where the frame's document
/// went as the browser tells it.
const FRAMED_CHECK: &str = r"
- id: frame-refused
  means: blocked
  when: [&refused { fact: frame_urls, matches: 'check\.example/refused' }]
- id: frame-checks
  means: challenged
  check: passes-by-itself
  when:
    - { fact: frame_srcs, matches: 'check\.example/' }
    - not: *refused
";

fn framed_check() -> String {
    "<html><head><title>A moment</title></head><body>\
     <iframe src=\"https://check.example/checking\"></iframe></body></html>"
        .to_string()
}

fn frame_at(url: &str) -> Step {
    Step::Event(PageEvent::FrameAt {
        frame: "F".into(),
        url: url.into(),
    })
}

#[tokio::test(start_paused = true)]
async fn a_check_whose_frame_goes_on_to_its_refusal_is_judged_so_as_it_goes() {
    let life = Life(vec![
        (0, Step::Html(framed_check())),
        (0, commit("https://a.example/")),
        (5, frame_at("https://check.example/checking")),
        (10, parsed()),
        (10, rest(5)),
        // The page's own document shows nothing new: only its frame went
        // on.
        (3_000, frame_at("https://check.example/refused?t=bv")),
    ]);
    let judge = Judge::new(
        nr_shared::seed::Held::new(crate::judge::judges::with_rules(FRAMED_CHECK)),
        crate::judge::Limits::default(),
        Arc::new(nr_testing::site::PassThrough),
        nr_shared::time::Clock::simulated(crate::judge::judges::JUDGED_AT_MS),
    );
    let engine = engine_with(
        FakeBrowser {
            life,
            ..FakeBrowser::default()
        },
        judge,
        0,
    );
    let ctx = ctx(TASK_STEP);
    let started = Instant::now();
    engine.fetch(&ctx).await.unwrap();
    assert_eq!(
        started.elapsed(),
        ms(3_000),
        "looked at again as its frame went on, not at the end of its time"
    );
    let verdict = ctx.notes.noted().verdict().unwrap();
    assert_eq!(
        (verdict.means, verdict.rule.as_deref()),
        (Some(Means::Blocked), Some("frame-refused"))
    );
}

/// A unit holding what the page's documents submit, whose letting it go
/// is a read the page never answers (its main thread stuck).
struct NeverLetsGo;

#[async_trait]
impl crate::actions::Solver for NeverLetsGo {
    async fn solve(
        &self,
        _: &mut dyn crate::actions::Page,
        _: &str,
        _: Option<&str>,
        _: crate::actions::Given<'_>,
        _: Instant,
    ) -> Result<(), nr_shared::model::Failure> {
        Ok(())
    }

    fn document_script(&self) -> Option<&'static str> {
        Some("/* holds the page's submission */")
    }

    async fn let_go(&self, _: &dyn crate::actions::Page) -> bool {
        std::future::pending().await
    }
}

#[tokio::test(start_paused = true)]
async fn a_read_of_the_page_it_never_answers_fails_the_step_past_its_checks_time() {
    let life = Life(vec![
        (0, Step::Html(challenge())),
        (0, commit("https://a.example/")),
        (10, parsed()),
        (10, rest(5)),
    ]);
    let browser = FakeBrowser {
        life,
        ..FakeBrowser::default()
    };
    let engine = HeavyEngine::new(sizes(8), move |_| browser)
        .with_solvers(crate::actions::Solvers::none().with(&["submits-itself"], NeverLetsGo));
    let engine = Equipped::new(
        engine,
        crate::judge::judges::base(),
        crate::actions::Programs::default(),
    );
    let ctx = ctx(TASK_STEP);
    let started = Instant::now();
    let done = tokio::time::timeout_at(ctx.deadline, engine.fetch(&ctx))
        .await
        .expect("the step ends in its own time");
    assert_eq!(
        started.elapsed(),
        ms(10) + check_time() + ready::READ_TIME,
        "the read has the check's time and the read's"
    );
    let failure = failure(done.map(drop));
    assert_eq!(failure.reason, FailureReason::Timeout);
    assert!(
        failure.message.contains("main thread is stuck"),
        "{failure:?}"
    );
}

#[test]
fn declared() {
    use nr_shared::model::ContentKind;
    use nr_testing::formats::PICTURE;

    let decl = declaration(true, vec![PICTURE]);
    assert_eq!(decl.class(), Some(EngineClass::Heavy));
    for feature in [
        Feature::Proxy,
        Feature::Session,
        Feature::Render,
        Feature::WarmPages,
    ] {
        assert!(decl.features().contains(&feature));
    }
    assert_eq!(decl.outputs, vec![CONTENT, PICTURE]);
    // The kinds a browser takes.
    let kinds: Vec<&str> = decl.kinds().iter().map(ContentKind::as_str).collect();
    assert_eq!(kinds, ["html", "text", "json", "xml", "image"]);
    let bare = declaration(false, Vec::new());
    assert!(!bare.features().contains(&Feature::WarmPages));
    assert_eq!(bare.outputs, vec![CONTENT]);
}
