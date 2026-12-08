//! Navigation of the page's main frame, and the main document's response.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use chromey::cdp::browser_protocol::network::{
    EventResponseReceived, EventResponseReceivedExtraInfo, ResourceType,
};
use chromey::cdp::browser_protocol::page::{EventFrameNavigated, FrameId, ReloadParams};
use chromey::listeners::EventStream;
use futures::{FutureExt, StreamExt};
use http::HeaderMap;

use crate::browser::COMMAND_TIMEOUT;
use crate::error::{Error, Result};
use crate::helpers::{AbortOnDrop, headers_of};

/// What the main frame committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Commit {
    /// The document asked for.
    Document,
    /// The browser's own error page: the navigation got no reply, or one the browser would not
    /// show.
    ErrorPage,
}

/// One navigation of the main frame, from the moment it is sent.
pub struct Navigation {
    load: AbortOnDrop<chromey::Result<()>>,
    /// The load's outcome, once read.
    outcome: Option<Result<()>>,
    commit: Commit,
}

impl std::fmt::Debug for Navigation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Navigation")
            .field("outcome", &self.outcome)
            .field("commit", &self.commit)
            .finish_non_exhaustive()
    }
}

impl Navigation {
    /// What the main frame committed.
    pub fn commit(&self) -> Commit {
        self.commit
    }

    /// Its document's load came: the browser takes the page's next navigation at once.
    pub fn is_over(&self) -> bool {
        self.outcome.is_some() || self.load.0.is_finished()
    }

    /// Wait for the document's load event: its navigation's outcome.
    ///
    /// # Errors
    /// The navigation's failure, as the browser said it.
    pub async fn loaded(&mut self) -> Result<()> {
        if let Some(outcome) = &self.outcome {
            return outcome.clone();
        }
        let outcome = joined((&mut self.load.0).await);
        self.outcome = Some(outcome.clone());
        outcome
    }
}

fn joined(done: std::result::Result<chromey::Result<()>, tokio::task::JoinError>) -> Result<()> {
    match done {
        Ok(done) => done.map_err(Error::from),
        Err(e) => Err(Error::Other(format!("navigation task: {e}"))),
    }
}

/// What a main frame's commit (`Page.frameNavigated`) committed; none for a frame's.
fn commit_of(event: &EventFrameNavigated) -> Option<Commit> {
    event.frame.parent_id.is_none().then(|| {
        if event.frame.unreachable_url.is_some() {
            Commit::ErrorPage
        } else {
            Commit::Document
        }
    })
}

/// The main frame's commit among the events already received.
fn committed(commits: &mut EventStream<EventFrameNavigated>) -> Result<Commit> {
    loop {
        match commits.next().now_or_never() {
            Some(Some(event)) => {
                if let Some(commit) = commit_of(&event) {
                    return Ok(commit);
                }
            }
            Some(None) => return Err(Error::PageGone),
            None => {
                return Err(Error::Other(
                    "the navigation loaded and its main frame told no commit".into(),
                ));
            }
        }
    }
}

/// What a navigation whose load ended with `outcome` before its commit was read committed, by
/// `commit`, its main frame's commit among the events already received. One that loaded committed
/// it. One that failed committed the browser's own error page when that is there: a navigation
/// the browser goes on with past its failure (an error status with no body) tells its error page's
/// commit before its end, and its load tells the failure ([`Navigation::loaded`]). Else it failed
/// before it committed: the browser tells a navigation it gives up at once that it failed before
/// its error page commits.
fn ended_first(outcome: Result<()>, commit: Result<Commit>) -> Result<Commit> {
    match (outcome, commit) {
        (Ok(()), commit) => commit,
        (Err(_), Ok(Commit::ErrorPage)) => Ok(Commit::ErrorPage),
        (Err(err), _) => Err(err),
    }
}

/// Send the main frame off and return at its commit, the navigation going on in the returned
/// [`Navigation`].
pub(crate) async fn navigate<F>(page: &chromey::Page, go: F) -> Result<Navigation>
where
    F: Future<Output = chromey::Result<()>> + Send + 'static,
{
    let mut commits = page.event_listener::<EventFrameNavigated>().await?;
    let mut load = AbortOnDrop(tokio::spawn(go));
    loop {
        tokio::select! {
            done = &mut load.0 => {
                // Loaded (or failed) before its commit was read: the commit is among the events
                // already received.
                let outcome = joined(done);
                let commit = ended_first(outcome.clone(), committed(&mut commits))?;
                return Ok(Navigation { load, outcome: Some(outcome), commit });
            }
            event = commits.next() => match event {
                Some(event) => {
                    if let Some(commit) = commit_of(&event) {
                        return Ok(Navigation { load, outcome: None, commit });
                    }
                }
                None => return Err(Error::PageGone),
            },
        }
    }
}

/// Reload the main frame's document and return at its commit, read from the page's events, within
/// the one command bound ([`COMMAND_TIMEOUT`]).
pub(crate) async fn reload(page: &super::Page) -> Result<Commit> {
    let mut commits = page
        .session
        .page
        .event_listener::<EventFrameNavigated>()
        .await?;
    page.send(ReloadParams::default()).await?;
    let committed = async {
        loop {
            match commits.next().await {
                Some(event) => {
                    if let Some(commit) = commit_of(&event) {
                        return Ok(commit);
                    }
                }
                None => return Err(Error::PageGone),
            }
        }
    };
    tokio::time::timeout(COMMAND_TIMEOUT, committed)
        .await
        .map_err(|_| Error::Timeout)?
}

/// The main document's response: status and headers as the browser received them.
#[derive(Debug, Clone)]
pub struct Response {
    /// Its HTTP status.
    pub status: u16,
    /// Its headers as they came over the wire, `Set-Cookie` among them.
    pub headers: HeaderMap,
    /// Its address.
    pub url: String,
    /// Its request, as the `Network` domain names it.
    pub request: String,
}

/// The latest replies' headers told over the wire that are no current document's a page keeps.
const OTHERS: usize = 64;

/// The main frame's document responses as the page receives them.
pub struct DocumentResponses {
    events: Mutex<EventStream<EventResponseReceived>>,
    /// The headers replies came with over the wire, told apart from the responses, in either order.
    wire: tokio::sync::Mutex<EventStream<EventResponseReceivedExtraInfo>>,
    last: Mutex<Option<Arc<EventResponseReceived>>>,
    told: Mutex<Wire>,
}

impl std::fmt::Debug for DocumentResponses {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentResponses")
            .field("events", &self.events)
            .field("last", &self.last)
            .finish_non_exhaustive()
    }
}

fn is_document_of(event: &EventResponseReceived, main: &FrameId) -> bool {
    event.r#type == ResourceType::Document && event.frame_id.as_ref() == Some(main)
}

/// The headers replies came with over the wire, as told.
#[derive(Default)]
struct Wire {
    /// The current document's request, once its response was heard.
    request: Option<String>,
    /// Those of its request, in the order told: a redirect's before the reply it led to.
    document: Vec<Arc<EventResponseReceivedExtraInfo>>,
    /// The latest others, at most [`OTHERS`], the oldest left out first.
    others: VecDeque<Arc<EventResponseReceivedExtraInfo>>,
}

impl Wire {
    /// The current document's response is `request`'s: those of its request told so far are its.
    fn document(&mut self, request: &str) {
        if self.request.as_deref() == Some(request) {
            return;
        }
        let (document, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.others)
            .into_iter()
            .partition(|told| told.request_id.inner() == request);
        self.request = Some(request.to_string());
        self.document = document;
        self.others = others.into();
    }

    fn heard(&mut self, told: Arc<EventResponseReceivedExtraInfo>) {
        if self.request.as_deref() == Some(told.request_id.inner().as_str()) {
            self.document.push(told);
            return;
        }
        if self.others.len() == OTHERS {
            self.others.pop_front();
        }
        self.others.push_back(told);
    }

    /// The headers the current document's reply of `status` came with.
    fn of(&self, status: i64) -> Option<&serde_json::Value> {
        self.document
            .iter()
            .rev()
            .find(|told| told.status_code == status)
            .map(|told| told.headers.inner())
    }
}

impl DocumentResponses {
    pub(crate) async fn watch(page: &chromey::Page) -> Result<Self> {
        Ok(Self {
            events: Mutex::new(page.event_listener::<EventResponseReceived>().await?),
            wire: tokio::sync::Mutex::new(
                page.event_listener::<EventResponseReceivedExtraInfo>()
                    .await?,
            ),
            last: Mutex::new(None),
            told: Mutex::default(),
        })
    }

    /// Take the responses received so far, `keep` deciding which is recorded, and the wire's
    /// headers told so far.
    fn drain(
        &self,
        wire: Option<&mut EventStream<EventResponseReceivedExtraInfo>>,
        keep: impl Fn(&EventResponseReceived) -> bool,
    ) {
        let mut events = self.events.lock().expect("events lock");
        let mut last = self.last.lock().expect("last lock");
        let mut told = self.told.lock().expect("told lock");
        // Every event the page received before now is already in the channel.
        while let Some(Some(event)) = events.next().now_or_never() {
            if keep(&event) {
                told.document(event.request_id.inner());
                *last = Some(event);
            }
        }
        if let Some(wire) = wire {
            while let Some(Some(event)) = wire.next().now_or_never() {
                told.heard(event);
            }
        }
    }

    /// A navigation starts: what came before is not its document.
    pub fn reset(&self) {
        let mut wire = self.wire.try_lock().ok();
        self.drain(wire.as_deref_mut(), |_| false);
        *self.last.lock().expect("last lock") = None;
        *self.told.lock().expect("told lock") = Wire::default();
    }

    /// The current document's response; none when the browser reported none.
    ///
    /// # Errors
    /// A page whose main frame cannot be read, or a status that is no HTTP status, is the error.
    pub async fn latest(&self, page: &super::Page) -> Result<Option<Response>> {
        let main = page
            .session
            .page
            .mainframe()
            .await?
            .ok_or_else(|| Error::Other("page has no main frame".into()))?;
        let mut wire = self.wire.lock().await;
        self.drain(Some(&mut wire), |event| is_document_of(event, &main));
        let Some(event) = self.last.lock().expect("last lock").clone() else {
            return Ok(None);
        };
        if !event.has_extra_info {
            return response_of(&event, event.response.headers.inner()).map(Some);
        }
        let told = async {
            loop {
                if let Some(headers) = self
                    .told
                    .lock()
                    .expect("told lock")
                    .of(event.response.status)
                {
                    return response_of(&event, headers);
                }
                match wire.next().await {
                    Some(told) => self.told.lock().expect("told lock").heard(told),
                    None => return Err(Error::PageGone),
                }
            }
        };
        tokio::time::timeout(COMMAND_TIMEOUT, told)
            .await
            .map_err(|_| Error::Timeout)?
            .map(Some)
    }
}

/// A document's response as the browser received it, with `headers` as they came.
fn response_of(event: &EventResponseReceived, headers: &serde_json::Value) -> Result<Response> {
    let response = &event.response;
    let status = u16::try_from(response.status).map_err(|_| {
        Error::Other(format!(
            "the document's status {} is no HTTP status",
            response.status
        ))
    })?;
    Ok(Response {
        status,
        headers: headers_of(headers),
        url: response.url.clone(),
        request: event.request_id.inner().clone(),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/page/navigate.rs"]
mod tests;
