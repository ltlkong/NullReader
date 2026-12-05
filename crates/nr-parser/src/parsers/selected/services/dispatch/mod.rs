//! The [`Parser`] implementation.

use async_trait::async_trait;
use html_markdown::{ParseOptions, ParsedPage};
use nr_shared::element_traces::KeptElement;
use nr_shared::model::{ContentKind, FormatSpec, Selector};

use crate::parsers::selected::helpers::dom::Dom;
use crate::parsers::selected::helpers::likeness::Likeness;
use crate::parsers::selected::outputs::selected::{Selected, Value};
use crate::parsers::selected::services::reads::{SelectorRead, read_selector};
use crate::parsers::selected::services::traces::{PageTraces, to_keep};
use crate::{Document, DocumentPage, OutputSink, Outputs, ParseError, Parser};

/// JSON: what each of the request's selectors read off the page, by its name.
pub(crate) const SELECTED: FormatSpec =
    FormatSpec::new("selected", "json", "application/json", true);

const OUTPUTS: &[FormatSpec] = &[SELECTED];

pub(crate) struct SelectedParser;

#[async_trait]
impl Parser for SelectedParser {
    fn name(&self) -> &'static str {
        "selected"
    }

    fn accepts(&self) -> &'static [ContentKind] {
        crate::parsers::helpers::PAGE
    }

    fn outputs(&self) -> &'static [FormatSpec] {
        OUTPUTS
    }

    async fn convert(
        &self,
        doc: Document,
        page: DocumentPage,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let sink = out.get(&SELECTED.format);
        // Keep the output open only through the handle that writes it.
        drop(out);
        match sink {
            Some(sink) => run(doc, &page, sink).await,
            None => Ok(()),
        }
    }
}

/// What the document's selectors read, as JSON, written to `sink`, and what the page taught, kept.
pub(crate) async fn run(
    doc: Document,
    page: &DocumentPage,
    sink: OutputSink,
) -> Result<(), ParseError> {
    let Document {
        url,
        snapshots,
        asked,
        element_traces,
        stop,
        ..
    } = doc;
    stop.check()?;
    // Asked with no selectors: nothing to read, nothing to learn.
    if asked.selectors.is_empty() {
        sink.write(Selected::default().to_json()).await?;
        return Ok(());
    }
    let traces = PageTraces::of(&asked)?;
    let kept = traces.read(&asked, &element_traces).await?;
    let now_ms = element_traces.clock.now_ms();
    let reading = asked.clone();
    let keys = traces.keys.clone();
    let (json, learned) = page
        .read("selected", move |page| {
            let stop = page.stop().clone();
            stop.check()?;
            let selectors: Vec<ToRead<'_>> = reading
                .selectors
                .iter()
                .zip(keys)
                .zip(&kept)
                .map(|(((name, selector), key), kept)| ToRead {
                    name,
                    selector,
                    key,
                    kept,
                })
                .collect();
            // The documents they are read on, each once.
            let mut documents: Vec<Option<&str>> = Vec::new();
            for one in &selectors {
                let on = one.selector.capture.as_deref();
                if !documents.contains(&on) {
                    documents.push(on);
                }
            }
            let mut selected = Selected::default();
            let mut taught = Vec::new();
            let mut read_some = false;
            for on in documents {
                let reading_on = selectors
                    .iter()
                    .filter(|one| one.selector.capture.as_deref() == on);
                let snapshot;
                let parsed = match on {
                    None => page.parsed()?,
                    Some(capture) => {
                        let Some(taken) = snapshots.iter().find(|s| s.name == capture) else {
                            for one in reading_on {
                                selected.values.insert(one.name.clone(), Value::One(None));
                                selected.failed.insert(
                                    one.name.clone(),
                                    format!("the capture {capture:?} was not taken"),
                                );
                            }
                            continue;
                        };
                        let text = html_encoding::decode(&taken.body, Some("utf-8"));
                        stop.check()?;
                        let told = || stop.told();
                        snapshot = ParsedPage::parse(
                            &text,
                            &url,
                            &ParseOptions {
                                looks: false,
                                stop: Some(&told),
                            },
                        )
                        .map_err(|_stopped| ParseError::Canceled)?;
                        &snapshot
                    }
                };
                stop.check()?;
                let dom = Dom::of(parsed.html());
                let mut likeness = Likeness::new(&dom);
                for one in reading_on {
                    stop.check()?;
                    let read = read_selector(&mut likeness, one.selector, one.kept);
                    read_some |= read.read_some();
                    selected.values.insert(one.name.clone(), read.value());
                    let learned = match read {
                        SelectorRead::Failed(why) => {
                            selected.failed.insert(one.name.clone(), why);
                            None
                        }
                        SelectorRead::Refound { alike, learned, .. } => {
                            selected.refound.insert(one.name.clone(), alike);
                            Some(learned)
                        }
                        SelectorRead::Found { learned, .. }
                        | SelectorRead::Missing { learned, .. } => Some(learned),
                    };
                    if let (Some(key), Some(learned)) = (&one.key, learned) {
                        taught.extend(to_keep(key.clone(), learned, one.kept, now_ms));
                    }
                }
            }
            if !read_some {
                taught.clear();
            }
            Ok((selected.to_json(), taught))
        })
        .await?;
    sink.write(json).await?;
    traces.keep(&asked, &element_traces, &learned).await;
    Ok(())
}

/// One of the request's selectors to read: its name, itself, its key and what the site keeps of it.
struct ToRead<'a> {
    name: &'a String,
    selector: &'a Selector,
    key: Option<String>,
    kept: &'a KeptElement,
}

#[cfg(test)]
#[path = "../../../../../tests/unit/parsers/selected/services/dispatch/mod.rs"]
mod tests;
