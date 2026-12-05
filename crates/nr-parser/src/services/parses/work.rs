//! One parse: read the document from the worker by its storage key, hand it to the parsers for its
//! file kind ([`ParseSpec::content`]) and requested formats, and store each format as produced
//! ([`nr_shared::producer`]).

#[cfg(test)]
#[path = "../../../tests/unit/services/parses/work.rs"]
mod tests;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use nr_shared::clients::WorkerClient;
use nr_shared::model::{Artifact, Failure, FailureReason, FormatSpec, ParseSpec, WaitedOn};
use nr_shared::producer::{OutputStore, file_channel};
use nr_shared::tasks::TaskContext;
use nr_shared::time::Clock;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;
use url::Url;

use crate::interfaces::{
    Asked, Document, ElementTraces, OutputSink, Outputs, ParseError, Snapshot, Stop,
};
use crate::page::Pages;
use crate::parsers::Parsers;

/// Chunks of one output in flight to storage.
const OUTPUT_DEPTH: usize = 32;

#[derive(Debug, thiserror::Error)]
pub(crate) enum PipelineError {
    /// The parse does not fit what this parser is, or its task what a parse needs.
    #[error("{0}")]
    Unfit(String),
    #[error("canceled")]
    Canceled,
    #[error("the task's deadline passed before the parse ended")]
    Deadline,
    #[error("the document was not read: {0}")]
    Document(String),
    #[error("{0}")]
    TooLarge(String),
    #[error("conversion failed: {0}")]
    Convert(String),
    #[error("storage failed: {0}")]
    Storage(String),
}

impl PipelineError {
    /// The failure the parse is recorded with.
    pub(crate) fn failure(&self, parser: &str) -> Failure {
        let reason = match self {
            PipelineError::Unfit(_) => FailureReason::Internal,
            PipelineError::Canceled => FailureReason::Canceled,
            PipelineError::Deadline => FailureReason::Timeout,
            PipelineError::TooLarge(_) => FailureReason::TooLarge,
            PipelineError::Convert(_) => FailureReason::Parser,
            PipelineError::Document(_) | PipelineError::Storage(_) => FailureReason::Storage,
        };
        let failure = Failure::new(reason, self.to_string());
        match self {
            PipelineError::Deadline => failure.waiting_on(WaitedOn::Parser {
                parser: parser.to_string(),
            }),
            _ => failure,
        }
    }
}

#[derive(Clone)]
pub(crate) struct Pipeline {
    /// The parsers it runs, as the one parser they registered.
    pub parsers: Parsers,
    /// Where each parse's document is read.
    pub worker: WorkerClient,
    /// Where its outputs are stored.
    pub output: OutputStore,
    /// The page side (the page parts and the notice lists), given with every document.
    pub pages: Pages,
    /// What the sites keep of the elements selectors found, given with every document.
    pub element_traces: ElementTraces,
    /// What a parse's deadline is read by.
    pub clock: Clock,
}

impl Pipeline {
    /// Run `parse` until it is done, `cancel` is told or its deadline passes, and return what it
    /// stored.
    pub(crate) async fn run(
        &self,
        parse: &ParseSpec,
        context: &TaskContext,
        cancel: CancellationToken,
    ) -> Result<Vec<Artifact>, PipelineError> {
        let (specs, asked) = self.fits(parse, context)?;
        let url = Url::parse(&parse.url)
            .map_err(|e| PipelineError::Unfit(format!("page address: {e}")))?;
        let stop = cancel.child_token();
        let _stop_once_left = stop.clone().drop_guard();
        let left = self.clock.remaining(parse.deadline_at_ms);
        let made = self.make(parse, specs, asked, url, Stop::new(stop));
        // On any failure, the outputs dropped without being finished make every store abort its
        // object instead of storing a truncated one.
        tokio::select! {
            made = made => made,
            () = cancel.cancelled() => Err(PipelineError::Canceled),
            () = tokio::time::sleep(left.max(Duration::from_millis(1))) => Err(PipelineError::Deadline),
        }
    }

    /// Read the document, convert it and store what the conversion makes, `specs` being the formats
    /// asked of it as this parser declared them.
    async fn make(
        &self,
        parse: &ParseSpec,
        specs: Vec<FormatSpec>,
        asked: Asked,
        url: Url,
        stop: Stop,
    ) -> Result<Vec<Artifact>, PipelineError> {
        let (body, snapshots) =
            tokio::try_join!(self.read(&parse.storage_key), self.snapshots(parse, &asked))?;

        // One store per format, started before the conversion so outputs flow to storage while they
        // are produced.
        let mut outputs = Outputs::default();
        let mut stores = Vec::with_capacity(specs.len());
        for spec in specs {
            let (sink, file) = file_channel(OUTPUT_DEPTH);
            outputs.insert(spec.format.clone(), OutputSink(sink));
            let output = self.output.clone();
            let (task, step) = (parse.task_id, parse.step_id);
            stores.push(tokio::spawn(async move {
                output.store(task, step, &spec, file).await
            }));
        }

        let doc = Document {
            url,
            charset: parse.charset.clone(),
            formats: parse.formats.clone(),
            body,
            snapshots,
            pages: self.pages.clone(),
            asked: Arc::new(asked),
            element_traces: self.element_traces.clone(),
            stop,
        };
        let parsers = self.parsers.clone();
        let kind = parse.content.clone();
        let converter_outputs = outputs.clone();
        // Aborted when this is dropped (the parse cancelled or past its deadline).
        let convert = AbortOnDropHandle::new(tokio::spawn(async move {
            parsers.convert(&kind, doc, converter_outputs).await
        }));
        let converted = match convert.await {
            Ok(done) => done,
            Err(join) => {
                return Err(PipelineError::Convert(format!(
                    "the converter stopped: {join}"
                )));
            }
        };
        match converted {
            Ok(()) => {}
            // An output closed under the converter: its store failed, and the store's error is what
            // happened.
            Err(ParseError::OutputClosed) => {
                drop(outputs);
                for store in stores {
                    if let Ok(Err(err)) = store.await {
                        return Err(PipelineError::Storage(err.to_string()));
                    }
                }
                return Err(PipelineError::Storage(
                    "an output closed before it was stored".into(),
                ));
            }
            Err(ParseError::TooLarge(err)) => return Err(PipelineError::TooLarge(err)),
            Err(ParseError::Canceled) => return Err(PipelineError::Canceled),
            Err(ParseError::Convert(err)) => return Err(PipelineError::Convert(err)),
        }
        outputs.finish().await;
        drop(outputs);

        // A storage key that is reported must be readable, so wait for the worker to confirm each
        // object.
        let mut artifacts = Vec::with_capacity(stores.len());
        for store in stores {
            artifacts.push(
                store
                    .await
                    .map_err(|e| PipelineError::Storage(e.to_string()))?
                    .map_err(|e| PipelineError::Storage(e.to_string()))?,
            );
        }
        Ok(artifacts)
    }

    /// The document, whole, read from the worker by its storage key: one buffer every reading of it
    /// shares.
    async fn read(&self, storage_key: &str) -> Result<Bytes, PipelineError> {
        let reply = self
            .worker
            .get_blob(storage_key)
            .await
            .map_err(|e| PipelineError::Document(nr_shared::error::chain(&e).to_string()))?;
        reply
            .bytes()
            .await
            .map_err(|e| PipelineError::Document(nr_shared::error::chain(&e).to_string()))
    }

    /// The snapshots of `parse`'s page its task's selectors name, each read whole, all at once.
    async fn snapshots(
        &self,
        parse: &ParseSpec,
        asked: &Asked,
    ) -> Result<Vec<Snapshot>, PipelineError> {
        let named = parse.snapshots.iter().filter(|snapshot| {
            asked
                .selectors
                .values()
                .any(|selector| selector.capture.as_deref() == Some(snapshot.name.as_str()))
        });
        futures::future::try_join_all(named.map(|snapshot| async move {
            let body = self.read(&snapshot.storage_key).await?;
            Ok(Snapshot {
                name: snapshot.name.clone(),
                body,
            })
        }))
        .await
    }

    /// What `parse` is to these parsers.
    fn fits(
        &self,
        parse: &ParseSpec,
        context: &TaskContext,
    ) -> Result<(Vec<FormatSpec>, Asked), PipelineError> {
        let name = self.parsers.name();
        let declaration = self.parsers.declaration();
        let kind = &parse.content;
        if !declaration
            .accepted()
            .iter()
            .any(|accepted| accepted.content == *kind)
        {
            let kinds: Vec<&str> = declaration
                .accepted()
                .iter()
                .map(|accepted| accepted.content.as_str())
                .collect();
            return Err(PipelineError::Unfit(format!(
                "parser `{name}` accepts {}, not {kind}",
                kinds.join(",")
            )));
        }
        let specs = parse
            .formats
            .iter()
            .map(|format| {
                declaration
                    .output(format)
                    .filter(|_| declaration.makes(kind, format))
                    .cloned()
                    .ok_or_else(|| {
                        PipelineError::Unfit(format!(
                            "parser `{name}` does not make {format} of {kind}"
                        ))
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let site = context
            .site()
            .ok_or_else(|| PipelineError::Unfit(format!("task {} has no plan", parse.task_id)))?;
        let asked = Asked {
            url: context.url.clone(),
            site: site.clone(),
            selectors: context.selectors.clone(),
        };
        Ok((specs, asked))
    }
}
