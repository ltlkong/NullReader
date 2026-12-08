//! A scrape step by the producer contract.

use nr_shared::model::Country;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::judge::{Held, Judged, Judgement};
use async_trait::async_trait;
use bytes::Bytes;
use futures::StreamExt;
use http::{HeaderMap, HeaderValue};
use nr_shared::model::{
    CountryChoice, EngineClass, Failure, FailureReason, Feature, Format, FormatSpec, Means, Plan,
    ScrapeJob, ScraperKind, SiteKeys, Step, StoredDocument, TaskId, TaskSpec, Verdict,
};
use nr_shared::producer::{Declaration, OutputStore, matching};
use nr_shared::tasks::StepStart;
use nr_shared::time::Clock;
use nr_testing::producer::{Stored, worker};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::super::StepWork;
use super::super::draft::Draft;
use super::super::work::Fetch;
use crate::content::{CONTENT, Content, Kind};
use crate::engine::{Equipment, FetchedPage, OutputFile, ScrapeEngine};
use crate::interfaces::{FetchContext, NetError, ScrapeError};
use crate::runtime::services::bundles::BundleCache;
use crate::runtime::services::document::DocumentService;
use crate::runtime::services::templates::TemplateFiler;
use nr_shared::stores::Heard;
use nr_shared::templates::{TemplateChange, TemplateStore};
use nr_testing::formats::{PICTURE, TEXT_A, TEXT_B};
use nr_testing::kinds::{heavy_a, light_a};
use nr_testing::templates::MemoryTemplateStore;

const PAGE: [&str; 3] = [
    "<html><head><title>A page</title></head><body>",
    "<main><h1>Hello</h1><p>Some text worth reading, long enough to be a page.</p></main>",
    "</body></html>",
];
const PNG: &[u8] = b"\x89PNG fake";

/// What the fake engine answers.
#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(&'static str, &'static str)>,
    /// Ends in this error after the page when set.
    broken: Option<fn() -> ScrapeError>,
    /// The address it finally came from, when not the one asked.
    final_url: Option<&'static str>,
    /// The engine judged the page itself, this (`Some(None)`: whole), and hands it over judged.
    judged: Option<Option<Judgement>>,
    /// The snapshots the step's captures took, by name, as the engine notes them.
    snapshots: Vec<(&'static str, &'static str)>,
    /// Its body, when not the page.
    body: Option<&'static [u8]>,
}

impl Reply {
    fn page() -> Self {
        Reply {
            status: 200,
            headers: vec![("content-type", "text/html; charset=utf-8")],
            broken: None,
            final_url: None,
            judged: None,
            snapshots: Vec::new(),
            body: None,
        }
    }

    /// Its body's chunks.
    fn chunks(&self) -> Vec<&'static [u8]> {
        match self.body {
            Some(body) => vec![body],
            None => PAGE.iter().map(|c| c.as_bytes()).collect(),
        }
    }
}

struct FakeEngine {
    declaration: Declaration,
    /// The files it makes itself besides the document, when a step asks.
    own: Vec<(FormatSpec, Bytes)>,
    reply: Reply,
    /// The files each fetch was asked for besides the document.
    asked: Mutex<Vec<Vec<Format>>>,
}

#[async_trait]
impl ScrapeEngine for FakeEngine {
    fn declaration(&self) -> Declaration {
        self.declaration.clone()
    }

    fn concurrency(&self) -> nr_shared::machine::Capacity {
        nr_testing::machine::places(1)
    }

    async fn fetch(&self, ctx: &FetchContext, _: &Equipment) -> Result<FetchedPage, ScrapeError> {
        self.asked.lock().unwrap().push(ctx.files.clone());
        ctx.notes.took(
            self.reply
                .snapshots
                .iter()
                .map(|(name, html)| crate::actions::Snapshot {
                    name: (*name).to_string(),
                    html: Bytes::from_static(html.as_bytes()),
                })
                .collect(),
            Vec::new(),
        );
        // What crossed its exit: the reply.
        let sent = self.reply.chunks();
        ctx.traffic.cross(sent.concat().len() as u64);
        let mut headers = HeaderMap::new();
        for (name, value) in &self.reply.headers {
            headers.insert(*name, HeaderValue::from_static(value));
        }
        let content = Content::of(
            headers.get("content-type").and_then(|v| v.to_str().ok()),
            sent[0],
        );
        let mut chunks: Vec<Result<Bytes, ScrapeError>> =
            sent.iter().map(|c| Ok(Bytes::from_static(c))).collect();
        if let Some(error) = self.reply.broken {
            chunks.push(Err(error()));
        }
        let final_url = self.reply.final_url.unwrap_or(ctx.url()).to_string();
        let mut page = match &self.reply.judged {
            None => FetchedPage::streaming(
                self.reply.status,
                headers,
                final_url,
                content,
                futures::stream::iter(chunks).boxed(),
                Instant::now(),
            ),
            // As an engine that drew the page does.
            Some(judgement) => {
                let document = Bytes::from(PAGE.concat());
                let judged = Judged {
                    held: Held {
                        chunks: vec![document],
                        ended: true,
                        judgement: judgement.clone(),
                    },
                };
                FetchedPage::judged(
                    self.reply.status,
                    headers,
                    final_url,
                    judged,
                    Instant::now(),
                )
            }
        };
        for (spec, data) in &self.own {
            if ctx.wants_file(&spec.format) {
                page.files.push(OutputFile {
                    format: spec.format.clone(),
                    data: data.clone(),
                });
            }
        }
        Ok(page)
    }
}

struct World {
    fetch: Fetch,
    engine: Arc<FakeEngine>,
    stored: Stored,
    /// Where the pages delivered are filed.
    templates: Arc<MemoryTemplateStore>,
    task: TaskId,
    /// What the step's claim read of its task.
    start: Mutex<StepStart>,
}

/// The test format of that name.
fn spec(format: &Format) -> FormatSpec {
    [CONTENT, PICTURE, TEXT_A, TEXT_B]
        .into_iter()
        .find(|s| &s.format == format)
        .expect("a test format")
}

/// The parser of the test's worlds: it makes text-a and text-b of a page.
fn parser_a() -> Producer {
    Producer {
        name: "parser-a",
        declaration: Declaration::parser([(Kind::Html.declared(), vec![TEXT_A, TEXT_B])]),
    }
}

async fn world(
    kind: ScraperKind,
    outputs: Vec<Format>,
    reply: Reply,
    requested: Vec<Format>,
) -> World {
    let outputs = outputs.iter().map(spec).collect();
    world_of(
        kind,
        outputs,
        vec![(PICTURE, Bytes::from_static(PNG))],
        vec![parser_a()],
        reply,
        requested,
    )
    .await
}

/// A parser registered in a world: its name and what it declares.
struct Producer {
    name: &'static str,
    declaration: Declaration,
}

async fn world_of(
    kind: ScraperKind,
    outputs: Vec<FormatSpec>,
    own: Vec<(FormatSpec, Bytes)>,
    parsers: Vec<Producer>,
    reply: Reply,
    requested: Vec<Format>,
) -> World {
    let declaration = Declaration::scraper(
        EngineClass::Light,
        vec![Feature::Proxy],
        crate::content::kinds(EngineClass::Light),
        outputs,
    );
    let engine = Arc::new(FakeEngine {
        declaration: declaration.clone(),
        own,
        reply,
        asked: Mutex::default(),
    });
    // The step's work, as the planner assigns it for the plan.
    let registered: Vec<(&str, &Declaration)> =
        parsers.iter().map(|p| (p.name, &p.declaration)).collect();
    let work = matching::assign(&requested, &declaration, &registered)
        .expect("every requested format has a producer");
    let plan = Plan {
        site: SiteKeys {
            origin: "http://origin.example".into(),
            template: None,
        },
        steps: vec![Step {
            sheets: false,
            id: 1,
            scraper: kind.clone(),
            class: nr_shared::model::EngineClass::Light,
            late_after_ms: None,
            exit_late_after_ms: None,
            proxy: None,
            route: nr_shared::model::Route::New,
            capture_session: false,
            timeout_ms: 60_000,
            offered_at_ms: 0,
            work,
        }],
        heard: Vec::new(),
        late: None,
        planned_at_ms: 0,
        notes: Vec::new(),
        site_actions: None,
    };
    let clock = Clock::simulated(1_700_000_000_000);
    let task = clock.new_id();
    let start = StepStart {
        spec: Some(TaskSpec {
            id: task,
            type_spec: nr_shared::model::TaskTypeSpec::Scrape,
            parent: None,
            url: Some("http://origin.example/page".into()),
            original_url: Some("http://origin.example/page".into()),
            origin: Some("http://origin.example".into()),
            formats: requested,
            country: Country::from_static("US"),
            country_chosen: CountryChoice::Default,
            actions: vec![],
            selectors: std::collections::BTreeMap::new(),
            deadline_at_ms: clock.now_ms() + 60_000,
            traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
            created_at_ms: clock.now_ms(),
            reply_to: None,
            max_age_ms: 0,
        }),
        plan: Some(plan),
        canceled: false,
        background: false,
    };
    let (worker, stored) = worker().await;
    let templates = Arc::new(MemoryTemplateStore::default());
    let fetch = Fetch {
        engine: engine.clone(),
        scraper: kind.clone(),
        kinds: declaration.kinds().to_vec(),
        templates: TemplateFiler::new(
            templates.clone(),
            clock,
            crate::runtime::config::machine::Filings {
                at_once: nr_testing::machine::places(1),
                bytes: 1 << 20,
            },
        ),
        equipment: Equipment {
            judge: judge(),
            acting: crate::actions::Acting::new(
                crate::actions::Programs::default(),
                crate::actions::Solvers::default(),
            ),
            store: crate::engine::equipped::store(),
        },
        documents: DocumentService {
            declaration,
            output: OutputStore::new(worker.clone()),
        },
        worker,
        sessions: BundleCache::new(1 << 20),
        clock,
    };
    World {
        fetch,
        engine,
        stored,
        templates,
        task,
        start: Mutex::new(start),
    }
}

impl World {
    async fn run(&self) -> (Result<(), Failure>, Draft) {
        self.run_step(false).await
    }

    /// The filings of the pages delivered, as the store says them.
    fn filings(&self) -> tokio::sync::mpsc::UnboundedReceiver<TemplateChange> {
        let (said, heard) = tokio::sync::mpsc::unbounded_channel();
        self.templates.follow(
            CancellationToken::new(),
            Box::new(move |heard| {
                if let Heard::Change(change) = heard {
                    let _ = said.send(change);
                }
            }),
        );
        heard
    }

    /// The step; `capture`: it is to capture a session.
    fn job(&self, capture: bool) -> ScrapeJob {
        serde_json::from_value(serde_json::json!({
            "task_id": self.task, "step_id": 1, "delivers": "page", "loads": "whole", "url": "http://origin.example/page",
            "site": {"origin": "http://origin.example", "template": null}, "proxy": null,
            "route": {"state": "new"}, "capture_session": capture, "actions": [], "deadline_at_ms": self.fetch.clock.now_ms() + 60_000, "country": "US", "traffic_left_bytes": nr_shared::tasks::TRAFFIC_LIMIT_BYTES
        }))
        .unwrap()
    }

    /// Run the step; `capture`: it is to capture a session.
    async fn run_step(&self, capture: bool) -> (Result<(), Failure>, Draft) {
        let job = self.job(capture);
        let mut draft = Draft::default();
        let start = self.start.lock().unwrap().clone();
        let result = self
            .fetch
            .run(
                &job,
                &start,
                &mut draft,
                Instant::now() + Duration::from_secs(60),
            )
            .await;
        (result, draft)
    }

    fn made(draft: &Draft) -> Vec<Format> {
        draft.artifacts.iter().map(|a| a.format.clone()).collect()
    }

    /// The artifact of `format` the step made.
    fn artifact<'d>(draft: &'d Draft, format: &Format) -> &'d nr_shared::model::Artifact {
        draft
            .artifacts
            .iter()
            .find(|a| a.format == *format)
            .expect("an artifact of the format")
    }
}

#[tokio::test]
async fn the_document_alone_is_stored_by_the_scraper_and_nothing_for_a_parse() {
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply::page(),
        vec![CONTENT.format],
    )
    .await;
    let mut filings = w.filings();
    let (result, draft) = w.run().await;
    result.unwrap();
    assert_eq!(World::made(&draft), vec![CONTENT.format]);
    assert_eq!(
        w.stored.ending("/1/content.html").unwrap(),
        PAGE.concat().as_bytes()
    );
    assert_eq!(w.stored.all().len(), 1);
    assert_eq!(draft.document, None, "no requested format needs a parser");
    assert_eq!(draft.bytes, PAGE.concat().len() as u64);
    // What its engine counted of the step's traffic, the step's record has.
    assert_eq!(draft.traffic.bytes(), PAGE.concat().len() as u64);
    // Delivered, the page is filed among its site's templates at the address its task planned,
    // under its task's origin.
    let filed = filings.recv().await.expect("the page is filed");
    assert_eq!(
        (filed.origin.as_str(), filed.version),
        ("http://origin.example", 1)
    );
    let held = w.templates.read("http://origin.example").await.unwrap();
    assert_eq!(held.templates, std::slice::from_ref(&filed.template));
    assert_eq!(filed.template.template.text(), "/page", "a page by itself");
    assert!(!filed.template.template.fingerprint.is_empty());
    assert_eq!(*w.engine.asked.lock().unwrap(), vec![Vec::<Format>::new()]);
    // Recorded: the scraper's own store, a whole page.
    assert_eq!(draft.verdict, Some(Verdict::whole()));
    let t = draft.timings;
    let (ttfb, hold, fetch) = (t.ttfb_ms.unwrap(), t.hold_ms.unwrap(), t.fetch_ms.unwrap());
    assert!(ttfb <= fetch && hold <= fetch, "{t:?}");
    assert!(t.store_ms.is_some() && t.render_ms.is_none(), "{t:?}");
}

#[tokio::test]
async fn a_format_a_parser_makes_has_the_document_stored_once_for_its_parse() {
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply::page(),
        vec![TEXT_A.format, TEXT_B.format],
    )
    .await;
    let (result, draft) = w.run().await;
    result.unwrap();
    // No artifact of its own: the document is stored for the parse alone.
    assert!(draft.artifacts.is_empty());
    assert_eq!(w.stored.all().len(), 1);
    assert_eq!(
        w.stored.ending("/1/content.html").unwrap(),
        PAGE.concat().as_bytes()
    );
    let document = draft.document.clone().expect("the document for the parse");
    assert!(
        document.storage_key.ends_with("/1/content.html"),
        "{}",
        document.storage_key
    );
    assert_eq!(
        document,
        StoredDocument {
            sheets: Vec::new(),
            content: Kind::Html.declared(),
            storage_key: document.storage_key.clone(),
            size: PAGE.concat().len() as u64,
            // The one its reply named.
            charset: Some("utf-8".into()),
            snapshots: Vec::new(),
        }
    );
    assert!(draft.timings.store_ms.is_some() && draft.timings.fetch_ms.is_some());
    assert_eq!(*w.engine.asked.lock().unwrap(), vec![Vec::<Format>::new()]);
}

/// The snapshots the step's captures took are stored beside the document its parse reads, in the
/// order taken, under keys of the step's.
#[tokio::test]
async fn the_snapshots_are_stored_with_the_document_for_its_parse_alone() {
    let snapshots = vec![("page1", "<p>one</p>"), ("page2", "<p>two</p>")];
    let parsed = world(
        light_a(),
        vec![CONTENT.format],
        Reply {
            snapshots: snapshots.clone(),
            ..Reply::page()
        },
        vec![TEXT_A.format],
    )
    .await;
    let (result, draft) = parsed.run().await;
    result.unwrap();
    let document = draft.document.expect("the document for the parse");
    let names: Vec<&str> = document.snapshots.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["page1", "page2"]);
    assert!(
        document.snapshots[1]
            .storage_key
            .ends_with("/1/snapshots/1.html"),
        "{}",
        document.snapshots[1].storage_key
    );
    assert_eq!(
        parsed.stored.ending("/1/snapshots/0.html").unwrap(),
        b"<p>one</p>"
    );
    assert!(draft.artifacts.is_empty(), "no snapshot is an artifact");
    assert_eq!(parsed.stored.all().len(), 3);

    let unparsed = world(
        light_a(),
        vec![CONTENT.format],
        Reply {
            snapshots: snapshots.clone(),
            ..Reply::page()
        },
        vec![CONTENT.format],
    )
    .await;
    let (result, draft) = unparsed.run().await;
    result.unwrap();
    assert_eq!(draft.document, None);
    assert_eq!(unparsed.stored.all().len(), 1, "the document alone");

    let failed = world(
        light_a(),
        vec![CONTENT.format],
        Reply {
            broken: Some(|| ScrapeError::network(NetError::Reset, "reset")),
            snapshots,
            ..Reply::page()
        },
        vec![TEXT_A.format],
    )
    .await;
    let (result, draft) = failed.run().await;
    assert!(result.is_err());
    assert!(draft.document.is_none());
    assert!(failed.stored.all().is_empty(), "no snapshot is stored");
}

#[tokio::test]
async fn a_mixed_request_the_scraper_stores_two_and_its_document_serves_the_parse_too() {
    let w = world(
        heavy_a(),
        vec![CONTENT.format, PICTURE.format],
        Reply::page(),
        vec![CONTENT.format, TEXT_A.format, PICTURE.format],
    )
    .await;
    let (result, draft) = w.run().await;
    result.unwrap();
    let mut made = World::made(&draft);
    made.sort();
    assert_eq!(made, vec![CONTENT.format, PICTURE.format]);
    // Stored by the scraper: the document as fetched, once, and the picture.
    assert_eq!(w.stored.all().len(), 2);
    assert_eq!(
        w.stored.ending("/1/content.html").unwrap(),
        PAGE.concat().as_bytes()
    );
    assert_eq!(w.stored.ending("/1/picture-a.png").unwrap(), PNG);
    // The parse reads the document's own artifact.
    let document = draft.document.clone().expect("the document for the parse");
    let artifact = World::artifact(&draft, &CONTENT.format);
    assert_eq!(
        (&document.storage_key, document.size),
        (&artifact.storage_key, artifact.size)
    );
    assert_eq!(*w.engine.asked.lock().unwrap(), vec![vec![PICTURE.format]]);
    assert!(draft.timings.store_ms.is_some());
}

/// The base seed, and a vendor of the test's own whose challenge says so in a header.
fn judge() -> crate::judge::Judge {
    crate::judge::judges::layered(&[
        ("vendors.yaml", "- id: vendor-a\n"),
        (
            "rules.yaml",
            "- id: vendor-a-challenge\n  vendor: vendor-a\n  means: challenged\n  \
             check: one-button\n  when: [header: { name: x-vendor-a, is: challenge }]\n",
        ),
    ])
}

#[tokio::test]
async fn nothing_is_stored_for_a_challenge_page() {
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply {
            status: 403,
            headers: vec![("content-type", "text/html"), ("x-vendor-a", "challenge")],
            ..Reply::page()
        },
        vec![CONTENT.format, TEXT_A.format],
    )
    .await;
    let (result, draft) = w.run().await;
    let failure = result.unwrap_err();
    assert_eq!(
        failure.reason,
        FailureReason::Blocked,
        "{}",
        failure.message
    );
    assert!(
        failure.message.contains("one-button"),
        "{}",
        failure.message
    );
    let verdict = draft.verdict.unwrap();
    assert_eq!(
        (verdict.means, verdict.vendor.as_deref()),
        (Some(Means::Challenged), Some("vendor-a"))
    );
    assert!(verdict.rule.is_some());
    assert!(draft.timings.hold_ms.is_some() && draft.timings.fetch_ms.is_none());
    assert!(draft.artifacts.is_empty() && draft.document.is_none());
    assert!(w.stored.all().is_empty());
}

#[tokio::test]
async fn a_page_answered_with_success_but_not_whole_fails_and_nothing_is_stored() {
    // A deeper address answered by the site's home page, with a 200.
    let w = world(
        heavy_a(),
        vec![CONTENT.format, PICTURE.format],
        Reply {
            final_url: Some("http://origin.example/"),
            ..Reply::page()
        },
        vec![CONTENT.format, TEXT_A.format, PICTURE.format],
    )
    .await;
    let (result, draft) = w.run().await;
    let failure = result.unwrap_err();
    assert_eq!(
        failure.reason,
        FailureReason::HttpStatus,
        "{}",
        failure.message
    );
    assert!(
        failure.message.contains("rule `sent-home`"),
        "{}",
        failure.message
    );
    assert_eq!(draft.verdict.unwrap().means, Some(Means::SentHome));
    assert!(draft.artifacts.is_empty() && draft.document.is_none());
    assert!(
        w.stored.all().is_empty(),
        "neither the document nor the picture"
    );
}

/// A light step whose render came to rest still judged incomplete.
#[tokio::test]
async fn a_light_render_at_rest_judged_incomplete_is_collected_not_whole() {
    let incomplete = crate::judge::judges::judgement(Means::Incomplete, None, None);
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply {
            judged: Some(Some(incomplete)),
            ..Reply::page()
        },
        vec![CONTENT.format, TEXT_A.format],
    )
    .await;
    let (result, draft) = w.run().await;
    let failure = result.unwrap_err();
    assert_eq!(
        failure.reason,
        FailureReason::NotWhole,
        "{}",
        failure.message
    );
    assert!(draft.artifacts.is_empty() && draft.document.is_none());
    assert!(w.stored.all().is_empty());

    let runner = super::super::draft::Runner {
        scraper: light_a(),
        instance: "i".into(),
    };
    let record = draft.into_record(&w.job(false), &runner, 0, Some(failure), Instant::now());
    assert!(nr_shared::tasks::ends::not_whole(&record));
    let counted =
        nr_shared::learning::counted(&record, true, Some(Country::from_static("US")), None)
            .expect("it adds");
    let kind_row = nr_shared::learning::Row::Kind {
        scraper: light_a(),
        state: nr_shared::learning::State::New,
    };
    let (_, counts) = counted
        .rows
        .iter()
        .find(|(row, _)| *row == kind_row)
        .expect("its kind's row");
    assert_eq!(
        (counts.passed, counts.collected, counts.whole),
        (1.0, 1.0, 0.0)
    );
}

#[tokio::test]
async fn nothing_is_stored_when_the_download_breaks() {
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply {
            broken: Some(|| ScrapeError::network(NetError::Reset, "reset")),
            ..Reply::page()
        },
        vec![CONTENT.format, TEXT_A.format],
    )
    .await;
    let (result, draft) = w.run().await;
    assert_eq!(result.unwrap_err().reason, FailureReason::Connect);
    assert!(w.stored.all().is_empty(), "no document is stored");
    assert!(draft.document.is_none());
}

#[tokio::test]
async fn a_document_over_its_engines_cap_fails_and_nothing_is_stored() {
    // As the light engine's HTTP client ends a body past its cap.
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply {
            broken: Some(|| Failure::new(FailureReason::TooLarge, "over the cap").into()),
            ..Reply::page()
        },
        vec![CONTENT.format, TEXT_A.format],
    )
    .await;
    let (result, draft) = w.run().await;
    let failure = result.unwrap_err();
    assert_eq!(failure.reason, FailureReason::TooLarge);
    assert!(w.stored.all().is_empty() && draft.artifacts.is_empty());
    assert!(draft.document.is_none());
}

#[tokio::test]
async fn a_task_no_longer_live_is_not_fetched() {
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply::page(),
        vec![CONTENT.format],
    )
    .await;
    // The step's claim found its task gone (stored and wiped, or expired).
    *w.start.lock().unwrap() = StepStart {
        spec: None,
        plan: None,
        canceled: false,
        background: false,
    };
    let (result, _) = w.run().await;
    assert_eq!(result.unwrap_err().reason, FailureReason::Canceled);
    assert!(w.engine.asked.lock().unwrap().is_empty());
}

/// A reply that is no page (a PDF, by its type) is stored whole as `content`, under its kind's
/// extension and the type it came with.
#[tokio::test]
async fn a_pdf_is_stored_as_content_of_its_kind_and_read_by_the_parsers_of_its_kind() {
    const PDF: &[u8] = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj";
    const WORDS: FormatSpec = FormatSpec::new("words-a", "txt", "text/plain; charset=utf-8", true);
    let reader = || Producer {
        name: "reader-a",
        declaration: Declaration::parser([(Kind::Pdf.declared(), vec![WORDS])]),
    };
    let pdf = || Reply {
        headers: vec![("content-type", "application/pdf")],
        body: Some(PDF),
        ..Reply::page()
    };
    let w = world_of(
        light_a(),
        vec![CONTENT],
        Vec::new(),
        vec![parser_a(), reader()],
        pdf(),
        vec![CONTENT.format, TEXT_A.format, WORDS.format],
    )
    .await;
    let (result, draft) = w.run().await;
    result.unwrap();
    let made: Vec<(Format, String)> = draft
        .artifacts
        .iter()
        .map(|a| (a.format.clone(), a.content_type.clone()))
        .collect();
    assert_eq!(made, vec![(CONTENT.format, "application/pdf".to_string())]);
    assert_eq!(w.stored.all().len(), 1);
    assert_eq!(w.stored.ending("/1/content.pdf").unwrap(), PDF);
    // Its parse reads the artifact, as the kind it came as.
    let document = draft.document.clone().expect("the file for the parse");
    let artifact = World::artifact(&draft, &CONTENT.format);
    assert_eq!(
        (&document.content, &document.storage_key),
        (&Kind::Pdf.declared(), &artifact.storage_key)
    );
    // No parser makes text-a of a PDF.
    let not_made: Vec<(&Format, &str)> = draft
        .not_made
        .iter()
        .map(|n| (&n.format, n.why.as_str()))
        .collect();
    assert_eq!(
        not_made,
        vec![(
            &TEXT_A.format,
            "the reply came as pdf (application/pdf), and no parser makes text-a of pdf"
        )]
    );
    assert_eq!(draft.verdict, Some(Verdict::whole()));

    // The words alone asked for: the reply is stored for the parse alone.
    let w = world_of(
        light_a(),
        vec![CONTENT],
        Vec::new(),
        vec![parser_a(), reader()],
        pdf(),
        vec![WORDS.format],
    )
    .await;
    let (result, draft) = w.run().await;
    result.unwrap();
    assert!(draft.artifacts.is_empty() && draft.not_made.is_empty());
    let document = draft.document.expect("the file for the parse");
    assert!(document.storage_key.ends_with("/1/content.pdf"));
    assert_eq!(document.content, Kind::Pdf.declared());
}

#[tokio::test]
async fn a_step_cancelled_before_it_started_fails_as_cancelled_without_fetching() {
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply::page(),
        vec![CONTENT.format],
    )
    .await;
    w.start.lock().unwrap().canceled = true;
    let (result, _) = w.run().await;
    assert_eq!(result.unwrap_err().reason, FailureReason::Canceled);
    assert!(w.engine.asked.lock().unwrap().is_empty(), "nothing fetched");
}

#[tokio::test]
async fn a_document_no_engine_judged_is_judged_once_here() {
    let w = world(
        light_a(),
        vec![CONTENT.format],
        Reply::page(),
        vec![CONTENT.format],
    )
    .await;
    let (result, draft) = w.run().await;
    result.unwrap();
    assert_eq!(draft.verdict, Some(Verdict::whole()));
}

#[tokio::test]
async fn a_page_its_engine_judged_is_not_judged_again() {
    // Judged whole by its engine, though the rules here would find a challenge in its reply.
    let challenged = vec![("content-type", "text/html"), ("x-vendor-a", "challenge")];
    let w = world(
        heavy_a(),
        vec![CONTENT.format],
        Reply {
            headers: challenged,
            judged: Some(None),
            ..Reply::page()
        },
        vec![CONTENT.format, TEXT_A.format],
    )
    .await;
    let (result, draft) = w.run().await;
    result.unwrap();
    assert_eq!(draft.verdict, Some(Verdict::whole()));
    assert_eq!(
        w.stored.ending("/1/content.html").unwrap(),
        PAGE.concat().as_bytes(),
        "the document the engine held is the one delivered"
    );
    assert_eq!(w.stored.all().len(), 1);
    assert_eq!(draft.bytes, PAGE.concat().len() as u64);
    // A document a tool serialised is UTF-8.
    let document = draft.document.expect("the document for the parse");
    assert_eq!(document.charset.as_deref(), Some("utf-8"));

    // Judged blocked by its engine, though the rules here would find it whole.
    let blocked = crate::judge::judges::judgement(Means::Blocked, None, None);
    let w = world(
        heavy_a(),
        vec![CONTENT.format],
        Reply {
            judged: Some(Some(blocked)),
            ..Reply::page()
        },
        vec![CONTENT.format],
    )
    .await;
    let (result, draft) = w.run().await;
    let failure = result.unwrap_err();
    assert_eq!(failure.reason, FailureReason::Blocked);
    assert!(failure.message.contains("rule `r`"), "{}", failure.message);
    assert_eq!(draft.verdict.unwrap().means, Some(Means::Blocked));
    assert!(w.stored.all().is_empty());
}

fn status(status: u16) -> Reply {
    Reply {
        status,
        ..Reply::page()
    }
}

#[tokio::test]
async fn the_sites_own_404_is_delivered_with_its_status_and_keeps_no_session() {
    let requested = || vec![CONTENT.format, TEXT_A.format];
    let w = world(light_a(), vec![CONTENT.format], status(404), requested()).await;
    let (result, draft) = w.run_step(true).await;
    result.unwrap();
    // The step succeeded with the site's answer.
    assert_eq!(draft.http_status, Some(404));
    let verdict = draft.verdict.clone().unwrap();
    assert_eq!(
        (verdict.means, verdict.rule.as_deref()),
        (Some(Means::NotFound), Some("status-404"))
    );
    assert_eq!(World::made(&draft), vec![CONTENT.format]);
    assert_eq!(
        w.stored.ending("/1/content.html").unwrap(),
        PAGE.concat().as_bytes()
    );
    assert_eq!(
        draft.document.as_ref().map(|d| &d.storage_key),
        Some(&World::artifact(&draft, &CONTENT.format).storage_key)
    );
    // No session is kept from it, and none was asked of the engine's page.
    assert!(draft.session_captured.is_none() && draft.capture_failure.is_none());

    // A whole page of the same step is asked for its session.
    let w = world(light_a(), vec![CONTENT.format], Reply::page(), requested()).await;
    let (result, draft) = w.run_step(true).await;
    result.unwrap();
    assert!(draft.capture_failure.is_some(), "the fake engine has none");

    // A 410 says the same and is no page to deliver.
    let w = world(light_a(), vec![CONTENT.format], status(410), requested()).await;
    let (result, draft) = w.run().await;
    let failure = result.unwrap_err();
    assert_eq!(failure.reason, FailureReason::NoSuchPage);
    assert_eq!(draft.http_status, Some(410));
    assert!(w.stored.all().is_empty() && draft.artifacts.is_empty());
    assert!(draft.document.is_none());
}

#[tokio::test]
async fn a_404_its_engine_judged_is_delivered_with_what_the_engine_made_of_it() {
    // As the heavy engine hands it over.
    let not_found = crate::judge::judges::judgement(Means::NotFound, None, None);
    let w = world(
        heavy_a(),
        vec![CONTENT.format, PICTURE.format],
        Reply {
            judged: Some(Some(not_found)),
            ..status(404)
        },
        vec![CONTENT.format, PICTURE.format],
    )
    .await;
    let (result, draft) = w.run().await;
    result.unwrap();
    assert_eq!(draft.http_status, Some(404));
    assert_eq!(w.stored.all().len(), 2);
    assert_eq!(w.stored.ending("/1/picture-a.png").unwrap(), PNG);
}
