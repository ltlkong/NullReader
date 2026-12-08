//! A task to parse and the parsers to parse it with, for the tests of this crate's parse service.

use nr_shared::model::Country;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use nr_shared::model::{
    ContentKind, CountryChoice, EngineClass, Format, ParseSpec, Plan, Selectors, SiteKeys, Step,
    StepId, TaskId, TaskSpec, TaskTypeSpec,
};
use nr_shared::producer::{Assignment, Conversion, OutputStore};
use nr_shared::tasks::TaskContext;
use nr_shared::time::Clock;
use nr_testing::formats::{DOC, PAGE as PAGE_KIND, TEXT_A, TEXT_B};
use nr_testing::kinds::light_a;
use tokio::sync::oneshot;

pub(crate) use crate::interfaces::asks::NOW;
use crate::interfaces::{Document, DocumentPage, Makes, Outputs, ParseError, Parser};
use crate::parsers::Parsers;
use crate::services::parses::Pipeline;
use crate::services::parses::worker::{Blobs, worker};

/// The step that won the task and stored its document.
pub(crate) const STEP: StepId = 3;

/// The task's page, as its step stored it.
pub(crate) const PAGE: &[u8] = b"<p>x</p>";

/// The charset the page's reply named.
pub(crate) const CHARSET: &str = "utf-8";

/// Writes, for every format it is asked to make, the format's name, the charset its document was
/// read by, and the document.
pub(crate) struct Echo;

#[async_trait]
impl Parser for Echo {
    fn makes(&self) -> &'static [Makes] {
        const KINDS: &[ContentKind] = &[PAGE_KIND];
        const MAKES: &[Makes] = &[
            Makes {
                format: TEXT_A,
                of: KINDS,
            },
            Makes {
                format: TEXT_B,
                of: KINDS,
            },
            Makes {
                format: DOC,
                of: KINDS,
            },
        ];
        MAKES
    }

    async fn convert(
        &self,
        doc: Document,
        _page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let charset = doc.charset.as_deref().unwrap_or("none");
        for format in &doc.formats {
            let [sink] = out.clone().take([format]);
            let sink = sink.expect("a sink per format made");
            sink.write(format!("{}:{charset}:", format.as_str()))
                .await?;
            sink.write(doc.body.clone()).await?;
        }
        Ok(())
    }
}

/// Echo's declaration; its conversion, on a blocking thread as a converter's work is, goes on until
/// its stop is told, then says it saw it and ends as told.
pub(crate) struct GoesOn {
    started: Mutex<Option<oneshot::Sender<()>>>,
    told: Mutex<Option<oneshot::Sender<()>>>,
}

impl GoesOn {
    /// It, and when it started and when it saw its stop told.
    pub(crate) fn new() -> (Self, oneshot::Receiver<()>, oneshot::Receiver<()>) {
        let (started, started_rx) = oneshot::channel();
        let (told, told_rx) = oneshot::channel();
        let parser = Self {
            started: Mutex::new(Some(started)),
            told: Mutex::new(Some(told)),
        };
        (parser, started_rx, told_rx)
    }
}

#[async_trait]
impl Parser for GoesOn {
    fn makes(&self) -> &'static [Makes] {
        Echo.makes()
    }

    async fn convert(
        &self,
        doc: Document,
        _page: Option<DocumentPage>,
        _out: Outputs,
    ) -> Result<(), ParseError> {
        let started = self.started.lock().unwrap().take().expect("one conversion");
        let told = self.told.lock().unwrap().take().expect("one conversion");
        tokio::task::spawn_blocking(move || {
            started.send(()).unwrap();
            while !doc.stop.told() {
                std::thread::yield_now();
            }
            told.send(()).unwrap();
            Err(ParseError::Canceled)
        })
        .await
        .unwrap()
    }
}

/// Echo's declaration; its conversion opens its first format, then writes its second until that
/// closes under it, holding the first open.
pub(crate) struct Floods;

#[async_trait]
impl Parser for Floods {
    fn makes(&self) -> &'static [Makes] {
        Echo.makes()
    }

    async fn convert(
        &self,
        doc: Document,
        _page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let [held, flooded] = &doc.formats[..] else {
            panic!("two formats asked");
        };
        let [Some(held), Some(flooded)] = out.take([held, flooded]) else {
            panic!("a sink per format made");
        };
        held.write(&b"opened"[..]).await?;
        loop {
            flooded.write(&[b'x'; 1024][..]).await?;
        }
    }
}

/// The task `id`, asking for `formats`.
pub(crate) fn spec(id: TaskId, formats: Vec<Format>) -> TaskSpec {
    TaskSpec {
        id,
        type_spec: TaskTypeSpec::Scrape,
        parent: None,
        url: Some("https://a.example/p".into()),
        original_url: Some("https://a.example/p".into()),
        origin: Some("https://a.example".into()),
        formats,
        country: Country::from_static("US"),
        country_chosen: CountryChoice::Default,
        actions: Vec::new(),
        selectors: Selectors::new(),
        deadline_at_ms: NOW + 60_000,
        traffic_limit_bytes: nr_shared::tasks::TRAFFIC_LIMIT_BYTES,
        created_at_ms: NOW,
        reply_to: None,
        max_age_ms: 0,
    }
}

/// The plan of a task asking for `formats`.
pub(crate) fn plan(formats: &[Format]) -> Plan {
    let echos: Vec<Format> = formats
        .iter()
        .filter(|f| **f != DOC.format && Echo.makes().iter().any(|made| made.format.format == **f))
        .cloned()
        .collect();
    let work = Assignment {
        own: formats
            .iter()
            .filter(|f| **f == DOC.format)
            .cloned()
            .collect(),
        conversions: if echos.is_empty() {
            Vec::new()
        } else {
            vec![Conversion {
                parser: "echo".into(),
                content: PAGE_KIND,
                formats: echos,
            }]
        },
    };
    Plan {
        site: SiteKeys {
            origin: "https://a.example".into(),
            template: None,
        },
        steps: vec![Step {
            sheets: false,
            id: STEP,
            scraper: light_a(),
            class: EngineClass::Light,
            late_after_ms: None,
            exit_late_after_ms: None,
            proxy: None,
            route: nr_shared::model::Route::New,
            capture_session: false,
            timeout_ms: 1_000,
            offered_at_ms: 0,
            work,
        }],
        heard: Vec::new(),
        late: None,
        planned_at_ms: 0,
        notes: Vec::new(),
        site_actions: None,
    }
}

/// What the parse's claim reads of the task `spec`.
pub(crate) fn context(spec: &TaskSpec) -> TaskContext {
    TaskContext::new(spec, Some(plan(&spec.formats)))
}

/// Where the winning step of task `task` stored its document.
pub(crate) fn document_key(task: TaskId) -> String {
    format!("a/20231114/{task}/{STEP}/doc-a.html")
}

/// The parse of task `task` its win sets for the echo parser: `formats` of its document.
pub(crate) fn parse(task: TaskId, formats: Vec<Format>) -> ParseSpec {
    ParseSpec {
        sheets: Vec::new(),
        task_id: task,
        step_id: STEP,
        parser: "echo".into(),
        content: PAGE_KIND,
        url: Some("https://a.example/p".into()),
        storage_key: document_key(task),
        charset: Some(CHARSET.into()),
        formats,
        deadline_at_ms: NOW + 60_000,
        snapshots: Vec::new(),
    }
}

/// The pipeline of `parser` alone, a family registered as `echo`, over a worker that holds no
/// document yet.
pub(crate) async fn pipeline(parser: Arc<dyn Parser>) -> (Pipeline, Blobs) {
    let (worker, blobs) = worker().await;
    let pipeline = Pipeline {
        parsers: Parsers::of("echo", vec![parser]),
        output: OutputStore::new(worker.clone()),
        worker,
        pages: crate::page::pages::pages(),
        element_traces: crate::interfaces::asks::element_traces(),
        clock: Clock::simulated(NOW),
    };
    (pipeline, blobs)
}
