//! Pauses a page's requests that match the caller's patterns and hands each to the caller's
//! handler.

use std::sync::Arc;

use async_trait::async_trait;
use base64::prelude::{BASE64_STANDARD, Engine as _};
use bytes::Bytes;
use chromey::cdp::browser_protocol::fetch::{
    ContinueRequestParams, DisableParams, EnableParams, EventRequestPaused, FailRequestParams,
    FulfillRequestParams, RequestPattern, RequestStage,
};
use chromey::cdp::browser_protocol::network::{self, ErrorReason};
use futures::StreamExt;
use http::HeaderMap;

use super::Page;
use super::events::ResourceType;
use super::storage::CookieReader;
use crate::error::{Error, Result, chain};
use crate::helpers::{AbortOnDrop, headers_of};

/// Which requests are paused, before they are sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    /// Of this kind only; any kind when none.
    pub kind: Option<ResourceType>,
    /// Matching this URL wildcard (`*` any characters, `?` one); any URL when none.
    pub url: Option<String>,
}

impl Pattern {
    /// Requests of `kind`.
    pub fn of(kind: ResourceType) -> Self {
        Self {
            kind: Some(kind),
            url: None,
        }
    }

    fn cdp(&self) -> RequestPattern {
        RequestPattern {
            url_pattern: self.url.clone(),
            resource_type: self.kind.map(ResourceType::cdp),
            request_stage: Some(RequestStage::Request),
        }
    }
}

/// Why a failed request failed, as the page sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailReason {
    /// Failed, for no reason more precise.
    Failed,
    /// Aborted.
    Aborted,
    /// Timed out.
    TimedOut,
    /// Access was denied.
    AccessDenied,
    /// Its connection closed.
    ConnectionClosed,
    /// Its connection was reset.
    ConnectionReset,
    /// Its connection was refused.
    ConnectionRefused,
    /// Its connection was aborted.
    ConnectionAborted,
    /// Its connection failed.
    ConnectionFailed,
    /// Its host's name did not resolve.
    NameNotResolved,
    /// There is no network.
    InternetDisconnected,
    /// Its address is unreachable.
    AddressUnreachable,
    /// The client blocked it (what a blocker answers).
    BlockedByClient,
    /// Blocked by what its response said (a cross-origin policy).
    BlockedByResponse,
}

impl FailReason {
    fn cdp(self) -> ErrorReason {
        match self {
            FailReason::Failed => ErrorReason::Failed,
            FailReason::Aborted => ErrorReason::Aborted,
            FailReason::TimedOut => ErrorReason::TimedOut,
            FailReason::AccessDenied => ErrorReason::AccessDenied,
            FailReason::ConnectionClosed => ErrorReason::ConnectionClosed,
            FailReason::ConnectionReset => ErrorReason::ConnectionReset,
            FailReason::ConnectionRefused => ErrorReason::ConnectionRefused,
            FailReason::ConnectionAborted => ErrorReason::ConnectionAborted,
            FailReason::ConnectionFailed => ErrorReason::ConnectionFailed,
            FailReason::NameNotResolved => ErrorReason::NameNotResolved,
            FailReason::InternetDisconnected => ErrorReason::InternetDisconnected,
            FailReason::AddressUnreachable => ErrorReason::AddressUnreachable,
            FailReason::BlockedByClient => ErrorReason::BlockedByClient,
            FailReason::BlockedByResponse => ErrorReason::BlockedByResponse,
        }
    }
}

/// A paused request, to be answered once.
#[derive(Debug)]
pub struct Paused {
    page: chromey::Page,
    event: Arc<EventRequestPaused>,
    answered: bool,
}

impl Paused {
    /// The request's address.
    pub fn url(&self) -> &str {
        &self.event.request.url
    }

    /// Its method.
    pub fn method(&self) -> &str {
        &self.event.request.method
    }

    /// What it is for, as the browser tells it: as its network layer types it ([`Pattern`]).
    pub fn kind(&self) -> ResourceType {
        ResourceType::from_cdp(&self.event.resource_type)
    }

    /// A request header as the page sent it, by name in any case.
    pub fn request_header(&self, name: &str) -> Option<&str> {
        self.event
            .request
            .headers
            .inner()
            .as_object()?
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .and_then(|(_, v)| v.as_str())
    }

    /// Its headers as the page sent them.
    pub fn request_headers(&self) -> HeaderMap {
        headers_of(self.event.request.headers.inner())
    }

    /// Its id in the `Network` domain, as the page's events name it.
    pub fn network_id(&self) -> Option<&str> {
        self.event
            .network_id
            .as_ref()
            .map(std::convert::AsRef::as_ref)
    }

    /// Asked by the page's main frame (not by one of its frames).
    pub fn in_main_frame(&self) -> bool {
        // A tab's main frame has the tab's target id.
        self.event.frame_id.as_ref() == self.page.target_id().as_ref()
    }

    /// Its body as the page sent it (`None`: it carries none).
    ///
    /// # Errors
    /// The browser did not give the body it said the request carries.
    pub async fn request_body(&self) -> Result<Option<Bytes>> {
        let request = &self.event.request;
        if request.has_post_data != Some(true) {
            return Ok(None);
        }
        if let Some(entries) = &request.post_data_entries {
            return carried(entries).map(Some);
        }
        let id = self
            .event
            .network_id
            .clone()
            .ok_or_else(|| Error::Other("request body: no network id to ask by".into()))?;
        let sent = self
            .page
            .execute(network::GetRequestPostDataParams::new(id))
            .await?
            .result;
        if sent.base64_encoded {
            BASE64_STANDARD
                .decode(sent.post_data.as_bytes())
                .map(|body| Some(Bytes::from(body)))
                .map_err(|e| Error::Other(format!("request body: {e}")))
        } else {
            Ok(Some(Bytes::from(sent.post_data.into_bytes())))
        }
    }

    /// The body of its reply, to be read once it was let go and answered, while the browser still
    /// holds it.
    pub fn reply_body(&self) -> Option<ReplyBody> {
        Some(ReplyBody {
            page: self.page.clone(),
            id: self.event.network_id.clone()?,
        })
    }

    /// Leave it unanswered for good.
    pub fn hold(mut self) {
        self.answered = true;
    }

    /// What the browser holds of the cookies it sends, read when asked.
    pub fn cookies(&self) -> CookieReader {
        CookieReader::of(self.page.clone())
    }

    /// Let it go on unchanged.
    ///
    /// # Errors
    /// The browser did not take the answer.
    pub async fn proceed(mut self) -> Result<()> {
        self.answered = true;
        continue_request(&self.page, &self.event).await
    }

    /// Answer it with this response instead of the network's, each header with its value's bytes as
    /// they are (`header_block`).
    ///
    /// # Errors
    /// A fulfilment the browser refused is the error and leaves it paused: the caller answers it
    /// then.
    pub async fn fulfil(
        &mut self,
        status: u16,
        headers: &[(&str, &[u8])],
        body: &[u8],
    ) -> Result<()> {
        let mut fulfil =
            FulfillRequestParams::new(self.event.request_id.clone(), i64::from(status));
        fulfil.binary_response_headers = Some(BASE64_STANDARD.encode(header_block(headers)).into());
        fulfil.body = Some(BASE64_STANDARD.encode(body).into());
        self.page.execute(fulfil).await?;
        self.answered = true;
        Ok(())
    }

    /// Fail it, as the page sees `reason`.
    ///
    /// # Errors
    /// The browser did not take the answer.
    pub async fn fail(mut self, reason: FailReason) -> Result<()> {
        self.answered = true;
        self.page
            .execute(FailRequestParams::new(
                self.event.request_id.clone(),
                reason.cdp(),
            ))
            .await?;
        Ok(())
    }
}

/// The body of a paused request's reply, read later ([`Paused::reply_body`]).
#[derive(Debug, Clone)]
pub struct ReplyBody {
    page: chromey::Page,
    id: network::RequestId,
}

impl ReplyBody {
    /// The body, once the request was answered.
    ///
    /// # Errors
    /// [`Error::Refused`] before the request was answered, or once the browser no longer holds the
    /// body.
    pub async fn read(&self) -> Result<Bytes> {
        let reply = self
            .page
            .execute(network::GetResponseBodyParams::new(self.id.clone()))
            .await?
            .result;
        if reply.base64_encoded {
            BASE64_STANDARD
                .decode(reply.body.as_bytes())
                .map(Bytes::from)
                .map_err(|e| Error::Other(format!("reply body: {e}")))
        } else {
            Ok(Bytes::from(reply.body.into_bytes()))
        }
    }
}

/// The body a paused request's entries carry: each entry's bytes, given as base64, one after the
/// other.
fn carried(entries: &[network::PostDataEntry]) -> Result<Bytes> {
    let mut body = Vec::new();
    for bytes in entries.iter().filter_map(|e| e.bytes.as_ref()) {
        let bytes: &str = bytes.as_ref();
        body.extend(
            BASE64_STANDARD
                .decode(bytes)
                .map_err(|e| Error::Other(format!("request body: {e}")))?,
        );
    }
    Ok(Bytes::from(body))
}

/// Headers as CDP's `binaryResponseHeaders` takes them.
fn header_block(headers: &[(&str, &[u8])]) -> Vec<u8> {
    let mut block = Vec::new();
    for (name, value) in headers {
        block.extend_from_slice(name.as_bytes());
        block.push(b':');
        block.extend_from_slice(value);
        block.push(0);
    }
    block
}

async fn continue_request(page: &chromey::Page, event: &EventRequestPaused) -> Result<()> {
    page.execute(ContinueRequestParams::new(event.request_id.clone()))
        .await?;
    Ok(())
}

/// A guard against a handler's bug.
impl Drop for Paused {
    fn drop(&mut self) {
        if self.answered {
            return;
        }
        let url = self.event.request.url.clone();
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            tracing::error!(%url, "a bug: a paused request was dropped unanswered, with no runtime to continue it");
            return;
        };
        tracing::error!(%url, "a bug: a paused request was dropped unanswered; it is continued");
        let (page, event) = (self.page.clone(), self.event.clone());
        rt.spawn(async move {
            if let Err(err) = continue_request(&page, &event).await {
                tracing::error!(%url, error = %chain(&err), "a paused request dropped unanswered was not continued");
            }
        });
    }
}

/// What decides about each paused request.
#[async_trait]
pub trait PauseHandler: Send + Sync + 'static {
    /// Answer `request` (one task per request: a slow one holds up no other).
    async fn paused(&self, request: Paused);
}

/// The page's paused requests, handed to its handler.
pub struct Interception {
    _task: AbortOnDrop<()>,
    page: chromey::Page,
    /// The patterns the page's Fetch domain has now (empty: not enabled).
    patterns: Vec<RequestPattern>,
}

impl std::fmt::Debug for Interception {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Interception")
            .field("page", &self.page)
            .field("patterns", &self.patterns)
            .finish_non_exhaustive()
    }
}

impl Interception {
    /// Hand every request the page pauses to `handler`.
    pub(crate) async fn start(page: &Page, handler: Arc<dyn PauseHandler>) -> Result<Self> {
        let page = page.session.page.clone();
        let mut events = page.event_listener::<EventRequestPaused>().await?;
        // chromey's name for "a listener of the user's answers".
        page.set_request_interception(false).await?;
        let answering = page.clone();
        let task = tokio::spawn(async move {
            while let Some(event) = events.next().await {
                let request = Paused {
                    page: answering.clone(),
                    event,
                    answered: false,
                };
                let handler = handler.clone();
                tokio::spawn(async move { handler.paused(request).await });
            }
        });
        Ok(Self {
            _task: AbortOnDrop(task),
            page,
            patterns: Vec::new(),
        })
    }

    /// Pause what `patterns` match from now on, and nothing else (none: the page's Fetch domain
    /// off).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Fetch.enable`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn pause(&mut self, patterns: &[Pattern]) -> Result<()> {
        let wanted: Vec<RequestPattern> = patterns.iter().map(Pattern::cdp).collect();
        if wanted == self.patterns {
            return Ok(());
        }
        if wanted.is_empty() {
            self.page.execute(DisableParams::default()).await?;
        } else {
            self.page
                .execute(EnableParams {
                    patterns: Some(wanted.clone()),
                    handle_auth_requests: None,
                })
                .await?;
        }
        self.patterns = wanted;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/intercept.rs"]
mod tests;
