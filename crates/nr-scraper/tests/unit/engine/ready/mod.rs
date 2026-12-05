//! The watch over a scripted live page, on simulated time: what wakes it, and what it comes to.

#![expect(
    clippy::disallowed_methods,
    reason = "tests run on simulated time: a sleep moves the paused clock"
)]

use std::sync::Mutex;
use std::time::Duration;

use crate::judge::Compiled;
use async_trait::async_trait;
use futures::StreamExt;
use http::HeaderMap;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::*;
use crate::engine::live::{LivePage, PageEvent, PageEvents};
use crate::judge::{Ended, RequestKind, Runs};

/// The base seed's rules: readiness is its `activity.yaml`'s.
fn rules() -> Compiled {
    crate::judge::judges::compiled(&[crate::judge::judges::base_dir()])
}

/// The base seed's activity of a page `runs`.
fn activity(runs: Runs) -> Activity {
    crate::judge::judges::base().activity(runs)
}

/// A page whose probe answers with what it is given, in order; past them, never.
struct Probed {
    answers: Mutex<Vec<serde_json::Value>>,
    /// What it was asked, in order.
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl LivePage for Probed {
    async fn html(&self, _: &str) -> Result<(bytes::Bytes, serde_json::Value), ScrapeError> {
        unreachable!("html")
    }
    async fn framed_html(
        &self,
        _: usize,
        _: tokio::time::Instant,
    ) -> Result<Option<bytes::Bytes>, ScrapeError> {
        unreachable!("framed_html")
    }
    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        unreachable!("url")
    }
    async fn documents(&self) -> u64 {
        unreachable!("documents")
    }
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        unreachable!("the test hands the events")
    }
    async fn add_world_script(&mut self, _: &str) -> Result<(), ScrapeError> {
        Ok(())
    }
    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError> {
        self.asked.lock().unwrap().push(expression.to_string());
        let next = {
            let mut answers = self.answers.lock().unwrap();
            (!answers.is_empty()).then(|| answers.remove(0))
        };
        match next {
            Some(serde_json::Value::String(e)) if e == MOVED => Err(ScrapeError::Moved(e)),
            Some(serde_json::Value::String(e)) => Err(ScrapeError::engine("evaluate", e)),
            Some(answer) => Ok(answer),
            None => std::future::pending().await,
        }
    }
}

/// The answer of a probe whose document went away under it.
const MOVED: &str = "the document went away";

fn reading(version: i64, pieces: u64) -> serde_json::Value {
    read(version, pieces, true)
}

fn read(version: i64, pieces: u64, loaded: bool) -> serde_json::Value {
    serde_json::json!({
        "version": version, "dom": version, "loaded": loaded, "unidled": false, "busy_ms": 0,
        "since_work_ms": 100, "pieces": pieces, "shown": 200, "content": 200, "brought_back": 0,
        "loaders_shown": 0
    })
}

fn page(answers: Vec<serde_json::Value>) -> Probed {
    Probed {
        answers: Mutex::new(answers),
        asked: Mutex::default(),
    }
}

fn events() -> (mpsc::UnboundedSender<PageEvent>, PageEvents) {
    let (tell, mut events) = mpsc::unbounded_channel();
    let stream = futures::stream::poll_fn(move |cx| events.poll_recv(cx)).boxed();
    (tell, stream)
}

fn committed() -> PageEvent {
    PageEvent::Committed {
        url: "https://a.example/".into(),
        error_page: false,
    }
}

const REST: Want = Want {
    rest: true,
    changes: false,
};

#[tokio::test(start_paused = true)]
async fn the_document_is_told_then_its_parse_then_rest_once_read() {
    let page = page(vec![reading(1, 10), reading(2, 10)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let mut seen = Vec::new();
    loop {
        let moment = watch.wait(&page, &mut events, &rules, REST, until).await;
        seen.push(moment.clone());
        if moment == Moment::Rest {
            break;
        }
    }
    assert_eq!(
        seen,
        [
            Moment::Committed { error_page: false },
            Moment::DomContentLoaded,
            Moment::Rest
        ]
    );
    assert_eq!(
        watch.times(Instant::now()).ready_held_by.as_deref(),
        Some("live-new-content")
    );
    let asked = page.asked.lock().unwrap();
    assert!(asked[0].contains("next(-1, false)"), "{asked:?}");
    assert!(
        asked[1].contains("next(1, true)"),
        "new content: read again at idle: {asked:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_young_request_wakes_the_watch_when_it_stops_counting() {
    let page = page(vec![reading(1, 0)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let started = Instant::now();
    tell.send(committed()).unwrap();
    tell.send(PageEvent::RequestSent {
        id: "1".into(),
        url: "https://other.example/feed".into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: None,
        named: false,
    })
    .unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let until = started + Duration::from_secs(60);
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    assert_eq!(started.elapsed(), Duration::from_millis(2_000));
}

/// A page whose main thread has no idle moment.
struct NeverIdle(Probed);

#[async_trait]
impl LivePage for NeverIdle {
    async fn html(&self, _: &str) -> Result<(bytes::Bytes, serde_json::Value), ScrapeError> {
        unreachable!("html")
    }
    async fn framed_html(
        &self,
        _: usize,
        _: tokio::time::Instant,
    ) -> Result<Option<bytes::Bytes>, ScrapeError> {
        unreachable!("framed_html")
    }
    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        unreachable!("url")
    }
    async fn documents(&self) -> u64 {
        unreachable!("documents")
    }
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        unreachable!("the test hands the events")
    }
    async fn add_world_script(&mut self, _: &str) -> Result<(), ScrapeError> {
        Ok(())
    }
    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError> {
        if expression.contains(", true)") {
            self.0.asked.lock().unwrap().push(expression.to_string());
            return std::future::pending().await;
        }
        self.0.evaluate(expression).await
    }
}

#[tokio::test(start_paused = true)]
async fn a_page_with_no_idle_moment_is_read_as_it_is_once_its_thread_counts_as_idle() {
    // A forum post page in a browser.
    let page = NeverIdle(page(vec![reading(1, 0), reading(2, 0)]));
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(15);
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    let ended = Instant::now();
    tell.send(PageEvent::RequestSent {
        id: "1".into(),
        url: "https://a.example/svc/graphql".into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: None,
        named: false,
    })
    .unwrap();
    tell.send(PageEvent::RequestEnded {
        id: "1".into(),
        ended: Ended::answered(200),
    })
    .unwrap();
    // Taken in as the walk's sight takes them.
    watch.drain(&mut events);
    let mut last = Moment::Gone;
    while !matches!(last, Moment::Rest | Moment::Until) {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    assert_eq!(
        last,
        Moment::Rest,
        "{:?}",
        watch.measurements(Instant::now())
    );
    assert_eq!(ended.elapsed(), rules.ready().busy_long());
    let asked = page.0.asked.lock().unwrap();
    let after: Vec<&str> = asked.iter().skip(1).map(String::as_str).collect();
    assert!(after[0].contains("next(1, true)"), "{asked:?}");
    assert!(after[1].contains("next(-1, false)"), "{asked:?}");
}

#[tokio::test(start_paused = true)]
async fn events_told_together_are_measured_together_at_the_watchs_bound() {
    // A forum post page in the light renderer.
    let page = page(vec![reading(1, 0)]);
    let mut watch = Watch::new(activity(Runs::Renderer), Duration::from_secs(20))
        .fetched(Duration::from_millis(1_212))
        .without_layout();
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(8);
    let sw = "https://a.example/sw.js";
    let told = [
        PageEvent::RequestSent {
            id: "26".into(),
            url: sw.into(),
            kind: RequestKind::Script,
            headers: HeaderMap::new(),
            document: Some("https://a.example/".into()),
            named: false,
        },
        PageEvent::RequestEnded {
            id: "26".into(),
            ended: Ended::answered(200),
        },
    ];
    let mut events: PageEvents = futures::stream::iter([committed(), PageEvent::DomContentLoaded])
        .chain(
            futures::stream::once(tokio::time::sleep_until(until))
                .flat_map(move |()| futures::stream::iter(told.clone())),
        )
        .chain(futures::stream::pending())
        .boxed();
    let mut last = Moment::Gone;
    while last != Moment::Until {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    let m = watch.measurements(Instant::now());
    assert_eq!((m.own_scripts_open, m.requests_open), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_probe_not_there_yet_is_asked_again_at_the_parse() {
    let page = page(vec![serde_json::Value::Null, reading(1, 0)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::Committed { error_page: false }
    );
    let at = Instant::now();
    // Asked before the document is parsed, the probe is not there yet.
    let _parse = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        tell.send(PageEvent::DomContentLoaded).unwrap();
        tell
    });
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::DomContentLoaded
    );
    assert_eq!(page.asked.lock().unwrap().len(), 1);
    assert_eq!(at.elapsed(), Duration::from_millis(300));
    // Asked again of the parsed document, it reads it.
    watch.wait(&page, &mut events, &rules, REST, until).await;
    assert_eq!(page.asked.lock().unwrap().len(), 2);
    assert!(watch.measurements(Instant::now()).reading.is_some());
}

#[tokio::test(start_paused = true)]
async fn a_probe_not_on_the_parsed_document_fails_the_watch() {
    let page = page(vec![serde_json::Value::Null]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let mut last = Moment::Gone;
    for _ in 0..3 {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    assert_eq!(last, Moment::Failed);
    let failure = nr_shared::error::chain(&watch.failure()).to_string();
    assert!(
        failure.contains("not on the page's parsed document"),
        "{failure}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_probe_that_fails_fails_the_watch_with_its_reason() {
    let page = page(vec![serde_json::Value::String("the tool broke".into())]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let mut last = Moment::Gone;
    for _ in 0..3 {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    assert_eq!(last, Moment::Failed);
    let failure = nr_shared::error::chain(&watch.failure()).to_string();
    assert!(failure.contains("the tool broke"), "{failure}");
}

#[tokio::test(start_paused = true)]
async fn a_document_whose_navigation_was_never_told_set_off_fails_the_watch() {
    let page = page(vec![read(1, 0, false)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::Committed { error_page: false }
    );
    // A second document commits with no start of its navigation told.
    tell.send(committed()).unwrap();
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::Failed
    );
    let failure = nr_shared::error::chain(&watch.failure()).to_string();
    assert!(failure.contains("never told set off"), "{failure}");
}

#[tokio::test(start_paused = true)]
async fn a_probe_whose_document_went_away_waits_for_the_next() {
    let page = page(vec![serde_json::Value::String(MOVED.into())]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let mut last = Moment::Gone;
    for _ in 0..3 {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    // Not asked again on this document: judged by what the tool tells.
    assert_eq!(last, Moment::Rest);
    assert_eq!(page.asked.lock().unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn new_content_is_a_change_when_asked_for() {
    let page = page(vec![reading(1, 3), reading(2, 9)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    let changes = Want {
        rest: false,
        changes: true,
    };
    let mut seen = Vec::new();
    for _ in 0..3 {
        seen.push(watch.wait(&page, &mut events, &rules, changes, until).await);
    }
    assert_eq!(
        seen,
        [
            Moment::Committed { error_page: false },
            Moment::Changed,
            Moment::Changed
        ]
    );
    assert_eq!(
        watch
            .measurements(Instant::now())
            .reading
            .map(|r| r.new_content),
        Some(6)
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_that_moved_is_not_at_rest_before_its_next_commit_and_has_its_time_from_then() {
    let page = page(vec![reading(1, 10), reading(2, 10)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    tokio::time::sleep(Duration::from_secs(5)).await;
    let moved = Instant::now();
    watch.moved(moved);
    // Its next commit not told, it is never at rest, and its time is up 20 s from the move.
    let moment = watch.wait(&page, &mut events, &rules, REST, until).await;
    assert_eq!(moment, Moment::TimeUp);
    assert_eq!(moved.elapsed(), Duration::from_secs(20));
}

#[tokio::test(start_paused = true)]
async fn the_document_a_page_moved_to_has_its_time_from_the_move_and_counts() {
    let page = page(vec![reading(1, 10), reading(2, 10)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    let moved = Instant::now();
    watch.moved(moved);
    tokio::time::sleep(Duration::from_secs(5)).await;
    tell.send(PageEvent::NavigationStarted).unwrap();
    tell.send(committed()).unwrap();
    let moment = watch.wait(&page, &mut events, &rules, REST, until).await;
    assert_eq!(moment, Moment::Committed { error_page: false });
    assert_eq!(watch.documents(), 2);
    // Never parsed: its time is up 20 s from the move, not from its commit.
    let moment = watch.wait(&page, &mut events, &rules, REST, until).await;
    assert_eq!(moment, Moment::TimeUp);
    assert_eq!(moved.elapsed(), Duration::from_secs(20));
}

#[tokio::test(start_paused = true)]
async fn a_document_has_its_time_from_its_commit() {
    let page = page(vec![read(1, 0, false)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let started = Instant::now();
    tell.send(committed()).unwrap();
    let until = started + Duration::from_secs(60);
    let mut last = Moment::Gone;
    for _ in 0..2 {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    assert_eq!(last, Moment::TimeUp, "never parsed");
    assert_eq!(started.elapsed(), Duration::from_secs(20));
}

#[tokio::test(start_paused = true)]
async fn a_document_a_service_unit_worked_on_has_the_steps_deadline_until_another_commits() {
    let page = page(vec![read(1, 0, false)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let started = Instant::now();
    let until = started + Duration::from_secs(120);
    // The step's own deadline, which a unit that asks an outside service has.
    let step = started + Duration::from_secs(90);
    tell.send(committed()).unwrap();
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::Committed { error_page: false }
    );
    assert_eq!(watch.time_up_at(), started + Duration::from_secs(20));
    watch.bound_until(step);
    assert_eq!(watch.time_up_at(), step, "in place of its cap");
    // The document the page goes to next has its cap again, from its commit.
    tell.send(PageEvent::NavigationStarted).unwrap();
    tell.send(committed()).unwrap();
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::Committed { error_page: false }
    );
    assert_eq!(watch.time_up_at(), Instant::now() + Duration::from_secs(20));
    // Given the step's deadline, a document never parsed has its time up then, not at its cap.
    watch.bound_until(step);
    let moment = watch.wait(&page, &mut events, &rules, REST, until).await;
    assert_eq!(moment, Moment::TimeUp, "never parsed");
    assert_eq!(started.elapsed(), Duration::from_secs(90));
}

#[tokio::test(start_paused = true)]
async fn a_request_is_given_the_time_its_document_took() {
    let page = page(vec![reading(1, 0)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let started = Instant::now();
    // The document commits 3 s after the navigation set off.
    tokio::time::sleep(Duration::from_secs(3)).await;
    tell.send(committed()).unwrap();
    tell.send(PageEvent::RequestSent {
        id: "1".into(),
        url: "https://other.example/feed".into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: None,
        named: false,
    })
    .unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let until = started + Duration::from_secs(60);
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    assert_eq!(watch.measurements(Instant::now()).document_ms, Some(3_000));
    // Its request held the page 3 s, not 2.
    assert_eq!(started.elapsed(), Duration::from_secs(6));
}

#[tokio::test(start_paused = true)]
async fn a_browser_gives_each_document_its_own_time() {
    let page = page(vec![read(1, 0, false)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let started = Instant::now();
    let until = started + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::Committed { error_page: false }
    );
    // The page sets off to another document 19 s in, which commits half a second later.
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(19)).await;
        tell.send(PageEvent::NavigationStarted).unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        tell.send(PageEvent::NavigationStarted).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        tell.send(committed()).unwrap();
        // Kept open: the page does not go away.
        std::future::pending::<()>().await;
    });
    let mut last = Moment::Gone;
    while !matches!(last, Moment::TimeUp | Moment::Until) {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    assert_eq!(last, Moment::TimeUp);
    assert_eq!(started.elapsed(), Duration::from_millis(39_500));
    let m = watch.measurements(Instant::now());
    assert_eq!((m.document_ms, m.documents), (Some(500), 2));
}

#[tokio::test(start_paused = true)]
async fn a_fetched_document_keeps_its_time_and_its_cap_counts_from_the_first_commit() {
    let page = page(vec![read(1, 0, false)]);
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Renderer), Duration::from_secs(15))
        .fetched(Duration::from_millis(4_200));
    let rules = rules();
    assert_eq!(watch.measurements(Instant::now()).document_ms, Some(4_200));
    let started = Instant::now();
    let until = started + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::Committed { error_page: false }
    );
    tokio::time::sleep(Duration::from_secs(10)).await;
    tell.send(PageEvent::NavigationStarted).unwrap();
    tell.send(committed()).unwrap();
    let mut last = Moment::Gone;
    while !matches!(last, Moment::TimeUp | Moment::Until) {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    assert_eq!(last, Moment::TimeUp);
    assert_eq!(started.elapsed(), Duration::from_secs(15));
    assert_eq!(watch.measurements(Instant::now()).document_ms, Some(4_200));
}

#[tokio::test(start_paused = true)]
async fn a_page_committing_more_than_the_most_documents_kept_navigating() {
    let page = page(Vec::new());
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    let most = crate::judge::MOST_REDIRECTS;
    let until = Instant::now() + Duration::from_secs(60);
    for _ in 0..=most {
        tell.send(PageEvent::NavigationStarted).unwrap();
        tell.send(committed()).unwrap();
    }
    let mut commits = 0;
    let last = loop {
        match watch.wait(&page, &mut events, &rules, REST, until).await {
            Moment::Committed { .. } => commits += 1,
            moment => break moment,
        }
    };
    assert_eq!(last, Moment::KeptNavigating);
    assert_eq!(commits, most + 1);
    assert_eq!(
        watch.times(Instant::now()).ready_held_by.as_deref(),
        Some(crate::judge::KEPT_NAVIGATING)
    );
    let failure = match watch.kept_navigating() {
        ScrapeError::Failed(failure) => failure,
        other => panic!("{other:?}"),
    };
    assert_eq!(failure.reason, nr_shared::model::FailureReason::NotWhole);
    assert!(
        failure.message.contains("`kept-navigating`"),
        "{}",
        failure.message
    );
}

/// A page still incomplete at its bound names the requests it still had open, the oldest first, a
/// few, each cut short.
#[tokio::test(start_paused = true)]
async fn a_page_unready_at_its_bound_names_its_open_requests_the_oldest_first() {
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    tell.send(committed()).unwrap();
    let long = format!("https://a.example/js/{}.js", "x".repeat(100));
    let sent = [
        (long.as_str(), RequestKind::Script),
        ("https://a.example/api/cart", RequestKind::Data),
        ("https://a.example/js/b.js", RequestKind::Script),
        ("https://a.example/api/recs", RequestKind::Data),
        ("https://a.example/js/c.js", RequestKind::Script),
    ];
    for (n, (url, kind)) in sent.into_iter().enumerate() {
        tell.send(PageEvent::RequestSent {
            id: n.to_string(),
            url: url.to_string(),
            kind,
            headers: HeaderMap::new(),
            document: None,
            named: false,
        })
        .unwrap();
        watch.drain(&mut events);
        tokio::time::advance(Duration::from_millis(100)).await;
    }
    let failure = match watch.unready(&rules(), "requests-open", Instant::now()) {
        ScrapeError::Failed(failure) => failure,
        other => panic!("{other:?}"),
    };
    let cut = format!("https://a.example/js/{}…", "x".repeat(59));
    assert!(
        failure.message.ends_with(&format!(
            "; 5 open, the oldest first: {cut}, https://a.example/api/cart, \
             https://a.example/js/b.js and 2 more"
        )),
        "{}",
        failure.message
    );
}

#[test]
fn what_is_in_view_is_not_measured_of_a_page_not_laid_out() {
    let mut reading = read(1, 0, true);
    reading["brought_back"] = 3.into();
    reading["loaders_shown"] = 5.into();
    let now = Instant::now();
    let mut laid_out = Watch::new(activity(Runs::Renderer), Duration::from_secs(20));
    let mut not_laid_out =
        Watch::new(activity(Runs::Renderer), Duration::from_secs(20)).without_layout();
    laid_out.answer(Ok(reading.clone()), true, now);
    not_laid_out.answer(Ok(reading), true, now);
    let measured = laid_out.measurements(now).reading.unwrap();
    assert_eq!(measured.loaders, crate::judge::Loaders::BroughtBack(3));
    let measured = not_laid_out.measurements(now).reading.unwrap();
    assert_eq!(measured.loaders, crate::judge::Loaders::Shown(5));
    assert_eq!(measured.shown_characters, 200);
}

/// A renderer's page whose probe gives each reading at the moment set for it, in order.
struct Timed {
    answers: Mutex<Vec<(Instant, serde_json::Value)>>,
    /// What it was asked, in order.
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl LivePage for Timed {
    async fn html(&self, _: &str) -> Result<(bytes::Bytes, serde_json::Value), ScrapeError> {
        unreachable!("html")
    }
    async fn framed_html(
        &self,
        _: usize,
        _: tokio::time::Instant,
    ) -> Result<Option<bytes::Bytes>, ScrapeError> {
        unreachable!("framed_html")
    }
    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        unreachable!("url")
    }
    async fn documents(&self) -> u64 {
        unreachable!("documents")
    }
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        unreachable!("the test hands the events")
    }
    async fn add_world_script(&mut self, _: &str) -> Result<(), ScrapeError> {
        Ok(())
    }
    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError> {
        self.asked.lock().unwrap().push(expression.to_string());
        let at = self.answers.lock().unwrap().first().map(|(at, _)| *at);
        let Some(at) = at else {
            return std::future::pending().await;
        };
        tokio::time::sleep_until(at).await;
        Ok(self.answers.lock().unwrap().remove(0).1)
    }
}

/// A renderer's page's reading.
fn drawn(version: i64, dom: u64, told: &[(&str, &str)]) -> serde_json::Value {
    let mut r = reading(version, 10);
    r["dom"] = dom.into();
    r["told"] = serde_json::json!(told);
    r
}

const APP: &str = "https://a.example/app.js";

/// A renderer's page opened on a document fetched in half a second.
fn rendered() -> Watch {
    Watch::new(activity(Runs::Renderer), Duration::from_secs(20))
        .fetched(Duration::from_millis(500))
        .without_layout()
}

/// The page's document, parsed, asking for its script `APP`, whose reply comes `came` after.
fn asks_its_script(
    tell: mpsc::UnboundedSender<PageEvent>,
    came: Duration,
) -> tokio::task::JoinHandle<()> {
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    tell.send(PageEvent::RequestSent {
        id: "1".into(),
        url: APP.into(),
        kind: RequestKind::Script,
        headers: HeaderMap::new(),
        document: Some("https://a.example/".into()),
        named: false,
    })
    .unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(came).await;
        tell.send(PageEvent::RequestEnded {
            id: "1".into(),
            ended: Ended::answered(200),
        })
        .unwrap();
        // Kept open: the page does not go away.
        std::future::pending::<()>().await;
    })
}

#[tokio::test(start_paused = true)]
async fn a_renderers_page_whose_script_draws_after_its_request_ended_rests_once_it_stops() {
    // The script's reply comes at 300 ms, its element runs it at 400 ms, and what it set off draws
    // again at 450 ms.
    let started = Instant::now();
    let ms = |n: u64| started + Duration::from_millis(n);
    let page = Timed {
        answers: Mutex::new(vec![
            (ms(0), drawn(1, 1, &[("added", APP)])),
            (ms(50), drawn(2, 1, &[])),
            (ms(400), drawn(3, 2, &[("ran", APP)])),
            (ms(450), drawn(4, 3, &[])),
            (ms(600), drawn(5, 3, &[])),
        ]),
        asked: Mutex::default(),
    };
    let (tell, mut events) = events();
    let _page = asks_its_script(tell, Duration::from_millis(300));
    let mut watch = rendered();
    let rules = rules();
    let until = started + Duration::from_secs(60);
    let mut at_rest = None;
    while at_rest.is_none() {
        if watch.wait(&page, &mut events, &rules, REST, until).await == Moment::Rest {
            at_rest = Some(started.elapsed());
        }
    }
    assert_eq!(at_rest, Some(Duration::from_millis(600)));
    assert_eq!(
        watch.times(started).ready_held_by.as_deref(),
        Some("live-dom-growing")
    );
    let asked = page.asked.lock().unwrap();
    assert_eq!(
        asked
            .iter()
            .map(|a| a.split("next(").nth(1).unwrap().split(')').next().unwrap())
            .collect::<Vec<_>>(),
        [
            "-1, false, 0",
            // Its DOM changed: read again at idle.
            "1, true, 1",
            // As it was, its script on its way: the next change.
            "2, false, 1",
            // Its script ran: read again at idle, as it changed again.
            "3, true, 2",
            "4, true, 2",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_renderers_script_whose_element_never_runs_it_holds_the_page_its_time_from_when_it_came()
{
    // The script's reply comes at 300 ms and its element never fires.
    let started = Instant::now();
    let page = Timed {
        answers: Mutex::new(vec![
            (started, drawn(1, 1, &[("added", APP)])),
            (started + Duration::from_millis(50), drawn(2, 1, &[])),
        ]),
        asked: Mutex::default(),
    };
    let (tell, mut events) = events();
    let _page = asks_its_script(tell, Duration::from_millis(300));
    let mut watch = rendered();
    let rules = rules();
    let second = started + Duration::from_secs(1);
    while watch.wait(&page, &mut events, &rules, REST, second).await != Moment::Until {}
    let m = watch.measurements(Instant::now());
    assert_eq!(
        (m.requests_open, m.newest_request_ms),
        (1, Some(700)),
        "on its way while not run, from its coming"
    );
    let until = started + Duration::from_secs(60);
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    assert_eq!(started.elapsed(), Duration::from_millis(2_300));
    assert_eq!(
        watch.times(started).ready_held_by.as_deref(),
        Some("live-requests-open")
    );
}

const ITEMS: &str = "https://a.example/api/items";

/// The page's document, parsed, asking for its data `ITEMS`, whose reply comes `came` after.
fn asks_its_data(
    tell: mpsc::UnboundedSender<PageEvent>,
    came: Duration,
) -> tokio::task::JoinHandle<()> {
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    tell.send(PageEvent::RequestSent {
        id: "1".into(),
        url: ITEMS.into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: Some("https://a.example/".into()),
        named: false,
    })
    .unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(came).await;
        tell.send(PageEvent::RequestEnded {
            id: "1".into(),
            ended: Ended::answered(200),
        })
        .unwrap();
        std::future::pending::<()>().await;
    })
}

#[tokio::test(start_paused = true)]
async fn a_renderers_data_request_ends_as_its_reply_comes() {
    // The data's reply comes at 300 ms and ends the request.
    let started = Instant::now();
    let ms = |n: u64| started + Duration::from_millis(n);
    let page = Timed {
        answers: Mutex::new(vec![
            (ms(0), drawn(1, 1, &[])),
            (ms(50), drawn(2, 1, &[])),
            (ms(400), drawn(3, 2, &[])),
            (ms(450), drawn(4, 2, &[])),
        ]),
        asked: Mutex::default(),
    };
    let (tell, mut events) = events();
    let _page = asks_its_data(tell, Duration::from_millis(300));
    let mut watch = rendered();
    let rules = rules();
    let until = started + Duration::from_secs(60);
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    assert_eq!(started.elapsed(), Duration::from_millis(450));
}

/// A data request with no reply is logged so as the page's time is up.
#[tokio::test(start_paused = true)]
async fn a_data_request_with_no_reply_is_logged_at_the_pages_time_up() {
    let started = Instant::now();
    let page = Timed {
        answers: Mutex::new(vec![(started, drawn(1, 1, &[]))]),
        asked: Mutex::default(),
    };
    let (tell, mut events) = events();
    // Its reply never comes.
    let _page = asks_its_data(tell, Duration::from_secs(3_600));
    let mut watch = Watch::new(activity(Runs::Renderer), Duration::from_secs(5))
        .fetched(Duration::from_millis(500))
        .without_layout();
    let rules = rules();
    let logs = nr_testing::logs::debugs();
    let until = started + Duration::from_secs(60);
    let mut last = Moment::Gone;
    while !matches!(last, Moment::Rest | Moment::TimeUp) {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    assert!(
        logs.said(&["data request still open, no reply yet", ITEMS]),
        "{:?}",
        logs.lines()
    );
}

#[tokio::test(start_paused = true)]
async fn a_renderers_page_strikes_a_place_by_its_new_content() {
    // Its content comes once, at its first reading.
    let page = Draws {
        changes: vec![(Instant::now(), 1)],
        work: Duration::ZERO,
    };
    let (tell, mut events) = events();
    let mut watch = rendered();
    let rules = rules();
    let until = Instant::now() + Duration::from_secs(60);
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let sent = |id: &str| PageEvent::RequestSent {
        id: id.into(),
        url: "https://a.example/events".into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: None,
        named: false,
    };
    for round in 0..5 {
        let id = round.to_string();
        tell.send(sent(&id)).unwrap();
        if round < 4 {
            let ended = Ended::answered(200);
            tell.send(PageEvent::RequestEnded { id, ended }).unwrap();
        }
        let started = Instant::now();
        let mut last = Moment::Gone;
        while last != Moment::Rest {
            last = watch.wait(&page, &mut events, &rules, REST, until).await;
        }
        if round == 4 {
            // It brought nothing three times: on its way, it holds nothing.
            assert!(started.elapsed() < Duration::from_secs(1));
            assert_eq!(watch.measurements(Instant::now()).requests_open, 0);
        }
    }
}

/// A renderer's page whose DOM changes at the moments given (in order), each change bringing the
/// pieces of content given.
struct Draws {
    changes: Vec<(Instant, u64)>,
    work: Duration,
}

#[async_trait]
impl LivePage for Draws {
    async fn html(&self, _: &str) -> Result<(bytes::Bytes, serde_json::Value), ScrapeError> {
        unreachable!("html")
    }
    async fn framed_html(
        &self,
        _: usize,
        _: tokio::time::Instant,
    ) -> Result<Option<bytes::Bytes>, ScrapeError> {
        unreachable!("framed_html")
    }
    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        unreachable!("url")
    }
    async fn documents(&self) -> u64 {
        unreachable!("documents")
    }
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        unreachable!("the test hands the events")
    }
    async fn add_world_script(&mut self, _: &str) -> Result<(), ScrapeError> {
        Ok(())
    }
    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError> {
        let asked = expression.split("next(").nth(1).unwrap_or_default();
        let mut asked = asked.split([',', ')']).map(str::trim);
        let version: i64 = asked.next().and_then(|v| v.parse().ok()).unwrap_or(-1);
        if asked.next() == Some("true") {
            if !self.work.is_zero() {
                tokio::time::sleep(self.work).await;
            }
        } else {
            // The change past `version`, unless the DOM changed past it.
            match usize::try_from(version).map(|v| self.changes.get(v)) {
                Ok(Some((at, _))) => tokio::time::sleep_until(*at).await,
                Ok(None) => std::future::pending().await,
                Err(_) => {}
            }
        }
        let now = Instant::now();
        let (dom, pieces) = self
            .changes
            .iter()
            .filter(|(at, _)| *at <= now)
            .fold((0u64, 0u64), |(dom, pieces), (_, n)| (dom + 1, pieces + n));
        let mut r = drawn(dom as i64, dom, &[]);
        r["pieces"] = pieces.into();
        Ok(r)
    }
}

/// A renderer's page that shows a loader inside `#player`, its player's placeholder.
#[derive(Default)]
struct Placeholder {
    version: Mutex<i64>,
    left: Mutex<bool>,
    /// What it was asked, in order.
    asked: Mutex<Vec<String>>,
}

#[async_trait]
impl LivePage for Placeholder {
    async fn html(&self, _: &str) -> Result<(bytes::Bytes, serde_json::Value), ScrapeError> {
        unreachable!("html")
    }
    async fn framed_html(
        &self,
        _: usize,
        _: tokio::time::Instant,
    ) -> Result<Option<bytes::Bytes>, ScrapeError> {
        unreachable!("framed_html")
    }
    async fn url(&self) -> Result<Option<String>, ScrapeError> {
        unreachable!("url")
    }
    async fn documents(&self) -> u64 {
        unreachable!("documents")
    }
    async fn events(&self) -> Result<PageEvents, ScrapeError> {
        unreachable!("the test hands the events")
    }
    async fn add_world_script(&mut self, _: &str) -> Result<(), ScrapeError> {
        Ok(())
    }
    async fn evaluate(&self, expression: &str) -> Result<serde_json::Value, ScrapeError> {
        self.asked.lock().unwrap().push(expression.to_string());
        if expression.contains(r##"__nrProbe.leave(["#player"])"##)
            && !std::mem::replace(&mut *self.left.lock().unwrap(), true)
        {
            *self.version.lock().unwrap() += 1;
        }
        let asked = expression.split("next(").nth(1).unwrap_or_default();
        let mut asked = asked.split([',', ')']).map(str::trim);
        let past: i64 = asked.next().and_then(|v| v.parse().ok()).unwrap_or(-1);
        let idle = asked.next() == Some("true");
        let version = *self.version.lock().unwrap();
        if !idle && past >= version {
            return std::future::pending().await;
        }
        let mut r = drawn(version, 1, &[]);
        r["loaders_shown"] = u64::from(!*self.left.lock().unwrap()).into();
        Ok(r)
    }
}

#[tokio::test(start_paused = true)]
async fn a_loader_a_refused_request_left_holds_the_page_no_more() {
    // A renderer's page whose own data request (its comments) stays on its way, with its player's
    // placeholder shown.
    let page = Placeholder::default();
    let (tell, mut events) = events();
    let mut watch = rendered();
    let rules = rules();
    let started = Instant::now();
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    tell.send(PageEvent::RequestSent {
        id: "1".into(),
        url: "https://a.example/api/comments".into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: Some("https://a.example/".into()),
        named: false,
    })
    .unwrap();
    let until = started + Duration::from_secs(5);
    loop {
        match watch.wait(&page, &mut events, &rules, REST, until).await {
            Moment::Until => break,
            Moment::Committed { .. } | Moment::DomContentLoaded => {}
            moment => panic!("{moment:?}"),
        }
    }
    assert_eq!(
        watch.times(started).ready_held_by.as_deref(),
        Some("live-loaders-shown"),
        "the placeholder holds the page while its comments are on their way"
    );
    assert!(
        page.asked
            .lock()
            .unwrap()
            .iter()
            .all(|a| !a.contains("leave(")),
        "nothing left yet"
    );

    // Told while the watch waits on a reading asked before: asked again.
    let left = tell.clone();
    tokio::spawn(async move {
        tokio::time::sleep_until(started + Duration::from_secs(6)).await;
        left.send(PageEvent::LeftBehind {
            selector: "#player".into(),
        })
        .unwrap();
    });
    let until = started + Duration::from_secs(10);
    assert_eq!(
        watch.wait(&page, &mut events, &rules, REST, until).await,
        Moment::Rest
    );
    assert_eq!(
        started.elapsed(),
        Duration::from_secs(6),
        "as soon as it was told"
    );
    let asked = page.asked.lock().unwrap();
    let last = asked.last().unwrap();
    assert!(
        last.starts_with(
            r##"globalThis.__nrProbe ? (__nrProbe.leave(["#player"]), __nrProbe.next("##
        ),
        "{last}"
    );
}

const COLUMN: &str = "https://a.example/svc/side-column";
const COMMENTS: &str = "https://a.example/svc/comments";
const EVENTS: &str = "https://a.example/svc/events";
const GRAPHQL: &str = "https://a.example/svc/graphql";
const PIXEL: &str = "https://px.a.example/v4/p";

/// A post page's data requests in the light renderer as (address, sent, ended), ms into the render.
fn post_page(until: u64) -> Vec<(&'static str, u64, u64)> {
    let mut requests = vec![(COLUMN, 0, 521), (COMMENTS, 267, 448)];
    for (place, first, takes) in [(EVENTS, 267, 300), (GRAPHQL, 417, 250), (PIXEL, 567, 350)] {
        for burst in (first..until).step_by(450) {
            requests.extend([0, 3].map(|n| (place, burst + n, burst + n + takes)));
        }
    }
    requests
}

/// The watch's events of a page committed and parsed at `started` that sends `requests`
/// (`post_page`), each told at its moment.
fn told(
    requests: &[(&str, u64, u64)],
    started: Instant,
) -> (PageEvents, tokio::task::JoinHandle<()>) {
    let mut told: Vec<(u64, PageEvent)> = Vec::new();
    for (n, (url, sent, ended)) in requests.iter().enumerate() {
        let id = n.to_string();
        told.push((
            *sent,
            PageEvent::RequestSent {
                id: id.clone(),
                url: (*url).into(),
                kind: RequestKind::Data,
                headers: HeaderMap::new(),
                document: Some("https://a.example/".into()),
                named: false,
            },
        ));
        let end = PageEvent::RequestEnded {
            id,
            ended: Ended::answered(200),
        };
        told.push((*ended, end));
    }
    told.sort_by_key(|(at, _)| *at);
    let (tell, events) = events();
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let later = told.split_off(told.partition_point(|(at, _)| *at == 0));
    for (_, event) in told {
        tell.send(event).unwrap();
    }
    let page = tokio::spawn(async move {
        for (at, event) in later {
            tokio::time::sleep_until(started + Duration::from_millis(at)).await;
            tell.send(event).unwrap();
        }
        std::future::pending::<()>().await;
    });
    (events, page)
}

#[tokio::test(start_paused = true)]
async fn places_that_bring_nothing_stop_holding_a_renderers_page_while_others_are_on_their_way() {
    // Post page in the light renderer.
    let started = Instant::now();
    let ms = move |n: u64| started + Duration::from_millis(n);
    let page = Draws {
        // The document drawn, then the comments and the column as their replies came.
        changes: vec![(ms(0), 10), (ms(448), 10), (ms(521), 10)],
        work: Duration::ZERO,
    };
    let requests = post_page(4_800);
    assert_eq!(requests.iter().map(|r| r.2).max(), Some(5_070));
    let (mut events, _page) = told(&requests, started);
    let mut watch = rendered();
    let rules = rules();
    let until = started + Duration::from_secs(60);
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    // The pixel's third end (1,820 ms), its third strike.
    assert_eq!(started.elapsed(), Duration::from_millis(1_920));
    let m = watch.measurements(Instant::now());
    assert_eq!(m.requests_open, 0, "{m:?}");
}

#[tokio::test(start_paused = true)]
async fn a_change_of_a_renderers_dom_that_brings_no_content_forgives_no_place() {
    // The same post page live (3 of 3 runs).
    let started = Instant::now();
    let ms = move |n: u64| started + Duration::from_millis(n);
    let requests = post_page(7_400);
    let mut changes = vec![(ms(0), 10), (ms(448), 10), (ms(521), 10)];
    changes.extend(
        requests
            .iter()
            .filter(|(url, _, _)| ![COLUMN, COMMENTS].contains(url))
            .map(|(_, _, ended)| (ms(ended + 10), 0)),
    );
    changes.sort_by_key(|(at, _)| *at);
    let page = Draws {
        changes,
        work: Duration::from_millis(30),
    };
    let (mut events, _page) = told(&requests, started);
    let mut watch = rendered();
    let rules = rules();
    let until = ms(7_400);
    let mut last = Moment::Gone;
    while !matches!(last, Moment::Rest | Moment::Until) {
        last = watch.wait(&page, &mut events, &rules, REST, until).await;
    }
    let m = watch.measurements(Instant::now());
    let held = watch.times(started).ready_held_by;
    assert_eq!(last, Moment::Rest, "held by {held:?}: {m:?}");
    // The pixel's third end (1,820 ms), read once the work of its reply ran (1,847 ms).
    assert_eq!(started.elapsed(), Duration::from_millis(1_920), "{held:?}");
    assert_eq!(m.requests_open, 0, "{m:?}");
}

/// The actions module reads `Probed` as the page evaluates.
#[async_trait]
impl crate::actions::Page for Probed {
    async fn click(&self, _: &str) -> Result<(), crate::actions::PageError> {
        unreachable!("click")
    }
    async fn type_text(&self, _: &str) -> Result<(), crate::actions::PageError> {
        unreachable!("type_text")
    }
    async fn press(&self, _: &str) -> Result<(), crate::actions::PageError> {
        unreachable!("press")
    }
    async fn wheel(&self, _: f64, _: f64, _: f64, _: f64) -> Result<(), crate::actions::PageError> {
        unreachable!("wheel")
    }
    async fn pointer_move(&self, _: f64, _: f64) -> Result<(), crate::actions::PageError> {
        unreachable!("pointer_move")
    }
    async fn pointer_down(&self, _: f64, _: f64) -> Result<(), crate::actions::PageError> {
        unreachable!("pointer_down")
    }
    async fn pointer_up(&self, _: f64, _: f64) -> Result<(), crate::actions::PageError> {
        unreachable!("pointer_up")
    }
    async fn find(
        &self,
        _: &str,
        _: Instant,
    ) -> Result<crate::actions::Area, crate::actions::PageError> {
        unreachable!("find")
    }
    async fn screencast(
        &self,
    ) -> Result<
        tokio::sync::watch::Receiver<Option<crate::actions::ScreenFrame>>,
        crate::actions::PageError,
    > {
        unreachable!("screencast")
    }
    async fn wait_for(&self, _: &str, _: Instant) -> Result<(), crate::actions::PageError> {
        unreachable!("wait_for")
    }
    async fn select_option(&self, _: &str, _: &str) -> Result<(), crate::actions::PageError> {
        unreachable!("select_option")
    }
    async fn reload(&mut self) -> Result<(), crate::actions::PageError> {
        unreachable!("reload")
    }
    fn reloaded(&self) -> bool {
        unreachable!("reloaded")
    }
    async fn document_set_cookies(&self) -> Result<bool, crate::actions::PageError> {
        unreachable!("document_set_cookies")
    }
    async fn posts(
        &self,
    ) -> Result<tokio::sync::watch::Receiver<crate::actions::Posts>, crate::actions::PageError>
    {
        unreachable!("posts")
    }
    async fn visit(
        &mut self,
        _: &str,
        _: tokio::time::Instant,
    ) -> Result<(), crate::actions::PageError> {
        unreachable!("visit")
    }
    async fn snapshot(
        &self,
        _: usize,
        _: Instant,
    ) -> Result<bytes::Bytes, crate::actions::PageError> {
        unreachable!("snapshot")
    }
    async fn read(&self, expression: &str) -> Result<serde_json::Value, crate::actions::PageError> {
        LivePage::evaluate(self, expression)
            .await
            .map_err(|e| match e {
                ScrapeError::Moved(why) => crate::actions::PageError::Moved(why),
                e => crate::actions::PageError::Tool(e.to_string()),
            })
    }
}

#[tokio::test(start_paused = true)]
async fn an_actions_target_is_waited_for_while_the_page_is_active_as_read_anew() {
    use crate::actions::Sight as _;
    // Target wait: a missing target is waited for while the page is active, and no longer once it
    // reads at rest.
    let page = page((1..=3).map(|v| reading(v, 10)).collect());
    let gives = |version| page.answers.lock().unwrap().push(reading(version, 10));
    let (tell, mut events) = events();
    let mut watch = Watch::new(activity(Runs::Browser), Duration::from_secs(20));
    let rules = rules();
    tell.send(committed()).unwrap();
    tell.send(PageEvent::DomContentLoaded).unwrap();
    let until = Instant::now() + Duration::from_secs(15);
    while watch.wait(&page, &mut events, &rules, REST, until).await != Moment::Rest {}
    let asked = || page.asked.lock().unwrap().clone();

    // At rest: told so once read as it is, at once.
    let at = Instant::now();
    let rested = Sight::new(&mut watch, &mut events, &rules)
        .rest(&page, at + Duration::from_secs(5))
        .await;
    assert!(rested.unwrap());
    assert_eq!(at.elapsed(), Duration::ZERO);
    assert!(
        asked().last().unwrap().contains("next(-1, false)"),
        "{:?}",
        asked()
    );

    // A request of its activity on its way: active to the target's bound.
    tell.send(PageEvent::RequestSent {
        id: "1".into(),
        url: "https://other.example/feed".into(),
        kind: RequestKind::Data,
        headers: HeaderMap::new(),
        document: None,
        named: false,
    })
    .unwrap();
    gives(4);
    let at = Instant::now();
    let rested = Sight::new(&mut watch, &mut events, &rules)
        .rest(&page, at + Duration::from_secs(1))
        .await;
    assert!(!rested.unwrap());
    assert_eq!(at.elapsed(), Duration::from_secs(1));

    // Once it ended, the page is read at its next idle moment, and at rest once its main thread was
    // idle `after_work_ms` after that end.
    tell.send(PageEvent::RequestEnded {
        id: "1".into(),
        ended: Ended::answered(200),
    })
    .unwrap();
    gives(5);
    let before = asked().len();
    let at = Instant::now();
    let rested = Sight::new(&mut watch, &mut events, &rules)
        .rest(&page, at + Duration::from_secs(5))
        .await;
    assert!(
        rested.unwrap(),
        "{:?}",
        watch.times(Instant::now()).ready_held_by
    );
    assert_eq!(at.elapsed(), Duration::from_millis(100));
    assert!(asked()[before].contains("next(-1, true)"), "{:?}", asked());

    // A document committed meanwhile is the driver's at its next wait, and the new document,
    // unread, is active.
    tell.send(PageEvent::NavigationStarted).unwrap();
    tell.send(committed()).unwrap();
    let at = Instant::now();
    let rested = Sight::new(&mut watch, &mut events, &rules)
        .rest(&page, at + Duration::from_secs(1))
        .await;
    assert!(!rested.unwrap());
    assert_eq!(
        watch
            .wait(
                &page,
                &mut events,
                &rules,
                REST,
                at + Duration::from_secs(2)
            )
            .await,
        Moment::Committed { error_page: false }
    );
}
