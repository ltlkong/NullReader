//! The `selected` parser: what each requested selector (CSS or XPath, by name) reads off the page,
//! as JSON, and for a selector that finds nothing, the element it found before on the same site
//! and place, refound by element likeness; what the page taught is kept.

mod dom;
mod likeness;
mod reads;
mod shape;
mod traces;

use async_trait::async_trait;
use doc_markdown::ParsedPage;
use nr_shared::element_traces::{KeptElement, LearnedElement};
use nr_shared::model::{FormatSpec, Selector};
use url::Url;

use self::dom::NodeTable;
use self::likeness::Likeness;
use self::reads::{Learned, SelectorRead, read_selector};
use self::shape::{Selected, Value};
use self::traces::{PageTraces, to_keep};
use crate::interfaces::parse_page;
use crate::parsers::page::{PAGE, page_of};
use crate::{
    Document, DocumentPage, Makes, OutputSink, Outputs, ParseError, Parser, Snapshot, Stop,
};

/// JSON: what each of the request's selectors read off the page, by its name.
pub(crate) const SELECTED: FormatSpec =
    FormatSpec::new("selected", "json", "application/json", true);

const MAKES: &[Makes] = &[Makes {
    format: SELECTED,
    of: PAGE,
}];

pub(crate) struct SelectedParser;

#[async_trait]
impl Parser for SelectedParser {
    fn makes(&self) -> &'static [Makes] {
        MAKES
    }

    async fn convert(
        &self,
        doc: Document,
        page: Option<DocumentPage>,
        out: Outputs,
    ) -> Result<(), ParseError> {
        let page = page_of(page)?;
        let [sink] = out.take([&SELECTED.format]);
        match sink {
            Some(sink) => run(doc, &page, sink).await,
            None => Ok(()),
        }
    }
}

/// What the document's selectors read, as JSON, written to `sink`, and what the page taught, kept.
async fn run(doc: Document, page: &DocumentPage, sink: OutputSink) -> Result<(), ParseError> {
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
    let kept = traces.read(&element_traces).await?;
    let now_ms = element_traces.clock.now_ms();
    let reading = asked.clone();
    let keys = traces.keys.clone();
    let (json, learned) = page
        .read("selected", move |page| {
            let stop = page.stop();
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
                let reading_on: Vec<&ToRead<'_>> = selectors
                    .iter()
                    .filter(|one| one.selector.capture.as_deref() == on)
                    .collect();
                let Some(capture) = on else {
                    let reads = read_all(page.parsed()?, &reading_on, stop)?;
                    for (one, read) in reading_on.iter().zip(reads) {
                        read_some |= read.read_some();
                        selected.values.insert(one.name.clone(), read.value());
                        let learned = noted(&mut selected, one.name, read, None);
                        taught.extend(learned.and_then(|learned| one.taught(learned, now_ms)));
                    }
                    continue;
                };
                let taken: Vec<&Snapshot> =
                    snapshots.iter().filter(|s| s.name == capture).collect();
                // A capture that took no snapshot, in a loop or not, is read by none of them.
                let Some(snapshot) = taken.first() else {
                    for one in &reading_on {
                        selected.values.insert(one.name.clone(), Value::One(None));
                        selected.failed.insert(
                            one.name.clone(),
                            format!("the capture {capture:?} was not taken"),
                        );
                    }
                    continue;
                };
                // A capture in a loop takes a snapshot a turn: read on each, a value a turn.
                if reading.looped.contains(capture) {
                    let mut turns: Vec<Vec<Value>> = vec![Vec::new(); reading_on.len()];
                    for (turn, snapshot) in (1u32..).zip(&taken) {
                        let parsed = parse(snapshot, url.as_ref(), stop)?;
                        let reads = read_all(&parsed, &reading_on, stop)?;
                        for ((one, read), values) in reading_on.iter().zip(reads).zip(&mut turns) {
                            read_some |= read.read_some();
                            values.push(read.value());
                            let learned = noted(&mut selected, one.name, read, Some(turn));
                            // What the site learns is of the first turn's page alone.
                            if turn == 1 {
                                taught.extend(
                                    learned.and_then(|learned| one.taught(learned, now_ms)),
                                );
                            }
                        }
                    }
                    for (one, values) in reading_on.iter().zip(turns) {
                        selected
                            .values
                            .insert(one.name.clone(), Value::Turns(values));
                    }
                    continue;
                }
                let parsed = parse(snapshot, url.as_ref(), stop)?;
                let reads = read_all(&parsed, &reading_on, stop)?;
                for (one, read) in reading_on.iter().zip(reads) {
                    read_some |= read.read_some();
                    selected.values.insert(one.name.clone(), read.value());
                    let learned = noted(&mut selected, one.name, read, None);
                    taught.extend(learned.and_then(|learned| one.taught(learned, now_ms)));
                }
            }
            if !read_some {
                taught.clear();
            }
            Ok((selected.to_json(), taught))
        })
        .await?;
    sink.write(json).await?;
    traces.keep(&element_traces, &learned).await;
    Ok(())
}

/// One of the request's selectors to read: its name, itself, its key and what the site keeps of it.
struct ToRead<'a> {
    name: &'a String,
    selector: &'a Selector,
    key: Option<String>,
    kept: &'a KeptElement,
}

impl ToRead<'_> {
    /// What the site keeps of what it `learned` on a page, at `now_ms`, when it has a key.
    fn taught(&self, learned: Learned, now_ms: u64) -> Option<LearnedElement> {
        let key = self.key.clone()?;
        to_keep(key, learned, self.kept, now_ms)
    }
}

/// What each of `reading` reads on `parsed`, in their order.
fn read_all(
    parsed: &ParsedPage,
    reading: &[&ToRead<'_>],
    stop: &Stop,
) -> Result<Vec<SelectorRead>, ParseError> {
    stop.check()?;
    let dom = NodeTable::of(parsed.html());
    let mut likeness = Likeness::new(&dom);
    reading
        .iter()
        .map(|one| {
            stop.check()?;
            Ok(read_selector(&mut likeness, one.selector, one.kept))
        })
        .collect()
}

/// The snapshot `taken` of the page at `url` (none for a page with no address), parsed: a
/// browser's serialisation, UTF-8.
fn parse(taken: &Snapshot, url: Option<&Url>, stop: &Stop) -> Result<ParsedPage, ParseError> {
    let text = html_encoding::decode(&taken.body, Some("utf-8"));
    parse_page(&text, url, None, stop)
}

/// What the selector `name` came to, `read` on a page (at `turn` of its loop, for a capture taken
/// in one), noted in `selected`: how it failed or was found again, the first turn's that did; what
/// the site learned of it, when it was read.
fn noted(
    selected: &mut Selected,
    name: &str,
    read: SelectorRead,
    turn: Option<u32>,
) -> Option<Learned> {
    match read {
        SelectorRead::Failed(why) => {
            let why = match turn {
                Some(turn) => format!("turn {turn}: {why}"),
                None => why,
            };
            selected.failed.entry(name.to_string()).or_insert(why);
            None
        }
        SelectorRead::Refound { alike, learned, .. } => {
            selected.refound.entry(name.to_string()).or_insert(alike);
            Some(learned)
        }
        SelectorRead::Found { learned, .. } | SelectorRead::Missing { learned, .. } => {
            Some(learned)
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/parsers/selected/mod.rs"]
mod tests;
