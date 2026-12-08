//! The style sheets a delivered page links to, read for its parses that read how the page looks
//! (owner, 2026-12-06: `ScrapeJob::sheets`): which they are (`doc_markdown::linked_sheets`, the
//! parser's own reading of the page's links), what the page loaded of them ([`LoadedSheets`], which
//! the page's request policy also gives a sheet again from), and each got one way
//! ([`SheetSource`]): as the page loaded it, nothing fetched, on a page a tool loaded ([`AsLoaded`]:
//! a browser's, a rendered light page); fetched as the page would ask for it on a light page never
//! rendered ([`Fetching`]), which nothing else loaded. Bounded by the step's deadline, at most
//! [`MOST_SHEETS`] sheets and [`MOST_SHEET_BYTES`] in all; a sheet left out is noted on the step,
//! which never fails for one.

mod fetch;

use std::collections::HashMap;

use async_trait::async_trait;
use bytes::Bytes;
use http::HeaderMap;
use url::Url;

pub(crate) use self::fetch::Fetching;
use super::live::{LivePage, PageEvent};
use super::ready::watch_until;
use crate::interfaces::FetchContext;

/// The most style sheets a step reads of its page, the first its page links to.
pub(crate) const MOST_SHEETS: usize = 32;

/// The most bytes of style sheets a step reads of its page, in all: a sheet past them, in the
/// page's order, is left out.
pub(crate) const MOST_SHEET_BYTES: usize = 4 * 1024 * 1024;

/// A style sheet a page links to, read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sheet {
    /// Its address, absolute, as the page's link names it.
    pub url: String,
    /// All of it, as it came.
    pub body: Bytes,
}

/// What became of a page's request for a style sheet, by the page's events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Loaded {
    /// Answered, its reply's headers and body handed with its end (the relay's).
    Body { headers: HeaderMap, body: Bytes },
    /// Answered, its body held by the tool under the request's id (a browser's).
    Held(String),
    /// Not answered with a sheet: why.
    Failed(String),
}

/// The style sheets the page's current document asked for, by their addresses, as its events tell
/// them ([`super::requests::PagePolicy::events`]).
#[derive(Debug, Default)]
pub(crate) struct LoadedSheets {
    /// The style sheets sent and not yet ended: their addresses by the requests' ids.
    sent: HashMap<String, String>,
    loaded: HashMap<String, Loaded>,
}

impl LoadedSheets {
    /// Take in what `event` tells; a document the main frame commits begins anew.
    pub(crate) fn event(&mut self, event: &PageEvent) {
        match event {
            PageEvent::Committed { .. } => {
                self.sent.clear();
                self.loaded.clear();
            }
            PageEvent::RequestSent {
                id,
                url,
                kind: crate::judge::RequestKind::Style,
                ..
            } => {
                self.sent.insert(id.clone(), url.clone());
            }
            PageEvent::RequestEnded { id, ended } => {
                let Some(url) = self.sent.remove(id) else {
                    return;
                };
                let loaded = match ended.status {
                    Some(status) if (200..300).contains(&status) => match &ended.body {
                        Some(body) => Loaded::Body {
                            headers: ended.headers.clone(),
                            body: body.clone(),
                        },
                        None => Loaded::Held(id.clone()),
                    },
                    Some(status) => {
                        Loaded::Failed(format!("the page's request was answered {status}"))
                    }
                    None => Loaded::Failed("the page's request failed".to_string()),
                };
                self.loaded.insert(url, loaded);
            }
            _ => {}
        }
    }

    /// What the current document's requests for style sheets came to, by their addresses.
    pub(crate) fn loaded(&self) -> HashMap<String, Loaded> {
        self.loaded.clone()
    }

    /// The reply's headers and body the current document's request for the style sheet at `url`
    /// came to, when it was answered with its body in hand (the relay's).
    pub(crate) fn body(&self, url: &str) -> Option<(&HeaderMap, &Bytes)> {
        match self.loaded.get(url)? {
            Loaded::Body { headers, body } => Some((headers, body)),
            Loaded::Held(_) | Loaded::Failed(_) => None,
        }
    }
}

/// How an engine gets a style sheet its page links to.
#[async_trait]
pub(crate) trait SheetSource: Send + Sync {
    /// The sheet at `url`, at most `most` bytes, or why it is not had.
    async fn get(&self, url: &Url, most: usize) -> Result<Bytes, String>;
}

/// The sheets as the page loaded them, nothing fetched (a browser's page, owner, 2026-12-06; a
/// rendered light page, owner, 2026-12-08: no second load of what the renderer loaded): each body
/// in hand as its load ended (the relay's), or read from the page by its request's id (a
/// browser's). A sheet the page did not load is left out.
pub(crate) struct AsLoaded<'a> {
    /// What the page's current document's requests for its sheets came to
    /// ([`super::requests::PagePolicy::loaded_sheets`]).
    pub(crate) loaded: HashMap<String, Loaded>,
    /// The page whose tool holds the bodies it loaded (a browser's); none where each came in hand
    /// (a renderer's, whose page is closed by then).
    pub(crate) page: Option<&'a dyn LivePage>,
}

#[async_trait]
impl SheetSource for AsLoaded<'_> {
    async fn get(&self, url: &Url, most: usize) -> Result<Bytes, String> {
        let body = match self.loaded.get(url.as_str()) {
            Some(Loaded::Body { body, .. }) => body.clone(),
            Some(Loaded::Held(id)) => {
                let Some(page) = self.page else {
                    return Err("its body is held by no page".to_string());
                };
                page.reply_body(id).await.map_err(|e| {
                    format!("its body was not read: {}", nr_shared::error::chain(&e))
                })?
            }
            Some(Loaded::Failed(why)) => return Err(why.clone()),
            None => return Err("the page did not load it".to_string()),
        };
        within(body, most)
    }
}

/// `body`, when it is no larger than `most` bytes.
fn within(body: Bytes, most: usize) -> Result<Bytes, String> {
    if body.len() > most {
        return Err(format!("larger than the {most} bytes a step reads"));
    }
    Ok(body)
}

/// The style sheets the page `html` (as its reply's `charset` reads it) at `url` links to, each got
/// from `source`, in the page's order: at most [`MOST_SHEETS`], all at once, by the step's
/// deadline, at most [`MOST_SHEET_BYTES`] in all. Each one left out is noted on the step, with why.
pub(crate) async fn read(
    ctx: &FetchContext,
    html: Bytes,
    charset: Option<&str>,
    url: &str,
    source: &dyn SheetSource,
) -> Vec<Sheet> {
    let page = match Url::parse(url) {
        Ok(page) => page,
        Err(err) => {
            ctx.notes.note(format!(
                "the page's style sheets were not read: its address: {err}"
            ));
            return Vec::new();
        }
    };
    let charset = charset.map(str::to_string);
    let linked = tokio::task::spawn_blocking(move || {
        let text = html_encoding::decode(&html, charset.as_deref());
        doc_markdown::linked_sheets(&text, Some(&page))
    })
    .await;
    let linked = match linked {
        Ok(linked) => linked,
        Err(join) => {
            ctx.notes
                .note(format!("the page's style sheets were not read: {join}"));
            return Vec::new();
        }
    };
    let left_out = |url: &Url, why: &str| {
        ctx.notes.note(format!("style sheet {url} left out: {why}"));
    };
    let taken = linked.len().min(MOST_SHEETS);
    for url in &linked[taken..] {
        left_out(url, &format!("past the {MOST_SHEETS} sheets a step reads"));
    }
    let until = watch_until(ctx.deadline);
    let got = futures::future::join_all(linked[..taken].iter().map(|url| async move {
        let got = tokio::time::timeout_at(until, source.get(url, MOST_SHEET_BYTES)).await;
        (url, got)
    }))
    .await;
    let mut total = 0;
    let mut sheets = Vec::with_capacity(got.len());
    for (url, got) in got {
        match got {
            Err(_) => left_out(url, "not read by the step's deadline"),
            Ok(Err(why)) => left_out(url, &why),
            Ok(Ok(body)) if total + body.len() > MOST_SHEET_BYTES => left_out(
                url,
                &format!("past the {MOST_SHEET_BYTES} bytes of sheets a step reads"),
            ),
            Ok(Ok(body)) => {
                total += body.len();
                sheets.push(Sheet {
                    url: url.to_string(),
                    body,
                });
            }
        }
    }
    sheets
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/sheets/mod.rs"]
mod tests;
