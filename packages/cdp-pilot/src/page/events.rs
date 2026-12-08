//! A page's events as one stream.

use std::collections::{HashMap, HashSet, VecDeque};
use std::pin::Pin;
use std::task::{Context, Poll};

use chromey::cdp::browser_protocol::network::{
    self, EventDataReceived, EventLoadingFailed, EventLoadingFinished, EventRequestWillBeSent,
    EventResponseReceived,
};
use chromey::cdp::browser_protocol::page::{
    EventDomContentEventFired, EventFrameDetached, EventFrameNavigated,
    EventFrameRequestedNavigation, EventFrameStartedNavigating, EventFrameStoppedLoading,
    EventLoadEventFired, FrameDetachedReason, FrameId, FrameStartedNavigatingNavigationType,
};
use chromey::cdp::browser_protocol::target::{
    EventAttachedToTarget, EventTargetDestroyed, EventTargetInfoChanged, TargetId,
};
use chromey::listeners::EventStream;
use futures::stream::BoxStream;
use futures::{Stream, StreamExt};
use http::HeaderMap;
use tokio::sync::mpsc;

use crate::helpers::{AbortOnDrop, headers_of};

/// What a request is for, as the browser tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceType {
    /// A document: a page's or a frame's.
    Document,
    /// A style sheet.
    Stylesheet,
    /// An image.
    Image,
    /// Audio or video.
    Media,
    /// A font.
    Font,
    /// A script.
    Script,
    /// A media element's text track (captions, subtitles).
    TextTrack,
    /// An `XMLHttpRequest`.
    Xhr,
    /// A `fetch()`.
    Fetch,
    /// A prefetch.
    Prefetch,
    /// An `EventSource`'s stream.
    EventSource,
    /// A WebSocket's opening request.
    WebSocket,
    /// The web app's manifest.
    Manifest,
    /// A signed exchange.
    SignedExchange,
    /// A ping: a link's `ping` or a beacon.
    Ping,
    /// A report of a Content Security Policy violation.
    CspViolationReport,
    /// A CORS preflight.
    Preflight,
    /// A federated sign-in's request (`FedCM`).
    FedCm,
    /// Anything else.
    Other,
}

impl ResourceType {
    pub(crate) fn from_cdp(kind: &network::ResourceType) -> Self {
        use network::ResourceType as R;
        match kind {
            R::Document => Self::Document,
            R::Stylesheet => Self::Stylesheet,
            R::Image => Self::Image,
            R::Media => Self::Media,
            R::Font => Self::Font,
            R::Script => Self::Script,
            R::TextTrack => Self::TextTrack,
            R::Xhr => Self::Xhr,
            R::Fetch => Self::Fetch,
            R::Prefetch => Self::Prefetch,
            R::EventSource => Self::EventSource,
            R::WebSocket => Self::WebSocket,
            R::Manifest => Self::Manifest,
            R::SignedExchange => Self::SignedExchange,
            R::Ping => Self::Ping,
            R::CspViolationReport => Self::CspViolationReport,
            R::Preflight => Self::Preflight,
            R::FedCm => Self::FedCm,
            R::Other => Self::Other,
        }
    }

    pub(crate) fn cdp(self) -> network::ResourceType {
        use network::ResourceType as R;
        match self {
            Self::Document => R::Document,
            Self::Stylesheet => R::Stylesheet,
            Self::Image => R::Image,
            Self::Media => R::Media,
            Self::Font => R::Font,
            Self::Script => R::Script,
            Self::TextTrack => R::TextTrack,
            Self::Xhr => R::Xhr,
            Self::Fetch => R::Fetch,
            Self::Prefetch => R::Prefetch,
            Self::EventSource => R::EventSource,
            Self::WebSocket => R::WebSocket,
            Self::Manifest => R::Manifest,
            Self::SignedExchange => R::SignedExchange,
            Self::Ping => R::Ping,
            Self::CspViolationReport => R::CspViolationReport,
            Self::Preflight => R::Preflight,
            Self::FedCm => R::FedCm,
            Self::Other => R::Other,
        }
    }
}

/// Something that happened in a page, as it happened.
#[derive(Debug, Clone, PartialEq)]
pub enum PageEvent {
    /// The page (any of its frames) sent a request.
    RequestSent {
        /// The browser's id of the request.
        id: String,
        /// Its address.
        url: String,
        /// What the browser says it is for, when it says.
        kind: Option<ResourceType>,
        /// Its headers as sent, as far as the browser tells them.
        headers: HeaderMap,
        /// The address of the document that sent it.
        document: String,
    },
    /// A request of the page was redirected: answered `status` with `headers`.
    RequestRedirected {
        /// The browser's id of the request.
        id: String,
        /// The redirect's status.
        status: Option<u16>,
        /// The redirect's headers.
        headers: HeaderMap,
    },
    /// A request's reply began to bring its body: its first bytes came, after its head. Told once a
    /// request, before its end.
    ReplyBegan {
        /// The browser's id of the request.
        id: String,
        /// Its reply's status, as `Network.responseReceived` told it.
        status: Option<u16>,
        /// Its reply's headers.
        headers: HeaderMap,
    },
    /// A request of the page ended.
    RequestEnded {
        /// The browser's id of the request.
        id: String,
        /// Its reply's status.
        status: Option<u16>,
        /// Its reply's headers.
        headers: HeaderMap,
        /// Why it failed, in the browser's words.
        error: Option<String>,
    },
    /// The main frame's request for a document failed, whatever reply it got.
    DocumentFailed {
        /// The document's address (its last hop's, when redirected).
        url: String,
        /// The status of the reply it got, as `Network.responseReceived` told it.
        status: Option<u16>,
        /// Why it failed, in the browser's words (`net::ERR_…`).
        error: String,
        /// The browser failed it for its reply alone, an error status with no body, which it does
        /// not show.
        bodyless: Option<HeaderMap>,
    },
    /// The main frame set off to another document.
    NavigationStarted,
    /// The main frame's navigation ended without a new document.
    NavigationEnded,
    /// The main frame committed a new document at `url`; `error_page`.
    Committed {
        /// The document's address.
        url: String,
        /// The browser's own error page.
        error_page: bool,
    },
    /// The main frame's document was parsed (DOMContentLoaded).
    DomContentLoaded,
    /// The main frame's load event.
    Loaded,
    /// A frame of the page (any but its main frame) stands at a document at `url`.
    FrameAt {
        /// The browser's id of the frame (a cross-site frame's target's, which is its frame's).
        frame: String,
        /// Its document's address.
        url: String,
    },
    /// A frame of the page went away.
    FrameGone {
        /// The browser's id of the frame.
        frame: String,
    },
}

/// A page's events, from when they were asked for, in order.
pub type PageEvents = BoxStream<'static, PageEvent>;

/// A status the browser told: one that is no HTTP status is none.
fn status_of(told: i64) -> Option<u16> {
    u16::try_from(told).ok()
}

/// A reply the browser told for a request of the page.
struct Reply {
    status: Option<u16>,
    headers: HeaderMap,
    /// Its first bytes came.
    began: bool,
}

/// The replies the browser told for the page's requests, kept until each request ends.
#[derive(Default)]
struct Replies(HashMap<String, Reply>);

impl Replies {
    /// Request `id` was answered `status` with `headers`.
    fn received(&mut self, id: String, status: Option<u16>, headers: HeaderMap) {
        let reply = Reply {
            status,
            headers,
            began: false,
        };
        self.0.insert(id, reply);
    }

    /// Bytes of request `id`'s reply came: the reply's head, the first time.
    fn came(&mut self, id: &str) -> Option<(Option<u16>, HeaderMap)> {
        let reply = self.0.get_mut(id).filter(|reply| !reply.began)?;
        reply.began = true;
        Some((reply.status, reply.headers.clone()))
    }

    /// Request `id` ended: the reply told for it, none when the browser told none.
    fn ended(&mut self, id: &str) -> (Option<u16>, HeaderMap) {
        self.0
            .remove(id)
            .map_or_default(|reply| (reply.status, reply.headers))
    }
}

/// The browser's error for a document whose reply is an error status with no body.
const BODYLESS_ERROR_STATUS: &str = "net::ERR_HTTP_RESPONSE_CODE_FAILURE";

struct Events {
    main: FrameId,
    started: EventStream<EventFrameStartedNavigating>,
    requested: EventStream<EventFrameRequestedNavigation>,
    navigated: EventStream<EventFrameNavigated>,
    sent: EventStream<EventRequestWillBeSent>,
    received: EventStream<EventResponseReceived>,
    /// The bytes of replies as they come.
    data: EventStream<EventDataReceived>,
    finished: EventStream<EventLoadingFinished>,
    failed: EventStream<EventLoadingFailed>,
    /// The replies and ends of requests told by a session the browser's handler does not know,
    /// which it hands over without their session: a dedicated worker's, which tells the reply and
    /// end of its script, a request the page told sent (Chrome loads a worker's script for it).
    elsewhere_received: EventStream<EventResponseReceived>,
    elsewhere_data: EventStream<EventDataReceived>,
    elsewhere_finished: EventStream<EventLoadingFinished>,
    elsewhere_failed: EventStream<EventLoadingFailed>,
    parsed: EventStream<EventDomContentEventFired>,
    loaded: EventStream<EventLoadEventFired>,
    stopped: EventStream<EventFrameStoppedLoading>,
    /// Frames of the page's process removed (or swapped out for a target of their own).
    detached: EventStream<EventFrameDetached>,
    /// Targets attached to the page: its cross-site frames among them.
    attached: EventStream<EventAttachedToTarget>,
    /// Every target's address as the browser tells it, and its end.
    changed: EventStream<EventTargetInfoChanged>,
    destroyed: EventStream<EventTargetDestroyed>,
    /// The page's cross-site frames, each with the address told last.
    cross_site: HashMap<TargetId, String>,
    /// Requests answered: their status and headers, until they end.
    replies: Replies,
    /// The main frame's requests for a document, by id, with their address, until they end.
    documents: HashMap<String, String>,
    /// The requests the page told sent, until they end: the only ones whose reply and end told
    /// elsewhere are the page's.
    asked: HashSet<String>,
    /// Told next, before anything more is read.
    queued: VecDeque<PageEvent>,
}

impl Events {
    /// Request `e` failed: its end is told, and for a request for the main frame's document, its
    /// failure after it, with the status of the reply it got.
    fn failure(&mut self, e: &EventLoadingFailed) {
        let id = e.request_id.inner().clone();
        self.asked.remove(&id);
        let (status, headers) = self.replies.ended(&id);
        let document = self.documents.remove(&id);
        self.queued.push_back(PageEvent::RequestEnded {
            id,
            status: None,
            headers: HeaderMap::new(),
            error: Some(e.error_text.clone()),
        });
        if let Some(url) = document {
            let bodyless =
                (status.is_some() && e.error_text == BODYLESS_ERROR_STATUS).then_some(headers);
            self.queued.push_back(PageEvent::DocumentFailed {
                url,
                status,
                error: e.error_text.clone(),
                bodyless,
            });
        }
    }

    /// Request `e` was answered.
    fn received(&mut self, e: &EventResponseReceived) {
        let headers = headers_of(e.response.headers.inner());
        self.replies.received(
            e.request_id.inner().clone(),
            status_of(e.response.status),
            headers,
        );
    }

    /// Bytes of request `id`'s reply came: that its reply began, the first time.
    fn came(&mut self, id: &str) -> Option<PageEvent> {
        self.replies
            .came(id)
            .map(|(status, headers)| PageEvent::ReplyBegan {
                id: id.to_string(),
                status,
                headers,
            })
    }

    /// Request `e` finished: its end, with the reply told for it.
    fn finished(&mut self, e: &EventLoadingFinished) -> PageEvent {
        let id = e.request_id.inner().clone();
        self.asked.remove(&id);
        self.documents.remove(&id);
        let (status, headers) = self.replies.ended(&id);
        PageEvent::RequestEnded {
            id,
            status,
            headers,
            error: None,
        }
    }

    fn next_ready(&mut self, cx: &mut Context<'_>) -> Poll<Option<PageEvent>> {
        let main = self.main.clone();
        loop {
            if let Some(event) = self.queued.pop_front() {
                return Poll::Ready(Some(event));
            }
            let mut ended = false;
            macro_rules! take {
                ($stream:expr, $event:ident => $map:expr) => {
                    match Pin::new(&mut $stream).poll_next(cx) {
                        Poll::Ready(Some($event)) => {
                            if let Some(mapped) = $map {
                                return Poll::Ready(Some(mapped));
                            }
                            // Told through the queue, or not one the page tells: look again.
                            continue;
                        }
                        Poll::Ready(None) => ended = true,
                        Poll::Pending => {}
                    }
                };
            }
            take!(self.started, e => (e.frame_id == main
            && !matches!(
                e.navigation_type,
                FrameStartedNavigatingNavigationType::SameDocument
                    | FrameStartedNavigatingNavigationType::HistorySameDocument
            ))
        .then_some(PageEvent::NavigationStarted));
            take!(self.requested, e => (e.frame_id == main).then_some(PageEvent::NavigationStarted));
            take!(self.destroyed, e => self
                .cross_site
                .remove(&e.target_id)
                .map(|_| PageEvent::FrameGone { frame: e.target_id.0.clone() }));
            // A frame swapped out for a target of its own lives on there.
            take!(self.detached, e => (e.reason == FrameDetachedReason::Remove).then(|| {
                let frame = e.frame_id.inner().clone();
                self.cross_site.remove(&TargetId(frame.clone()));
                PageEvent::FrameGone { frame }
            }));
            take!(self.navigated, e => {
                if e.frame.parent_id.is_some() {
                    Some(PageEvent::FrameAt {
                        frame: e.frame.id.inner().clone(),
                        url: e.frame.url.clone(),
                    })
                } else {
                    let error_page = e.frame.unreachable_url.is_some();
                    if error_page {
                        // The failure it stands for came before it: what the browser told of
                        // failures by now first.
                        while let Poll::Ready(Some(failed)) = Pin::new(&mut self.failed).poll_next(cx) {
                            self.failure(&failed);
                        }
                    }
                    self.queued.push_back(PageEvent::Committed {
                        url: e.frame.url.clone(),
                        error_page,
                    });
                    None
                }
            });
            take!(self.attached, e => {
                let frame = &e.target_info;
                if frame.r#type == "iframe" {
                    self.cross_site.insert(frame.target_id.clone(), frame.url.clone());
                }
                // One attached before its document has an address is told where it stands once it
                // has one.
                (frame.r#type == "iframe" && !frame.url.is_empty()).then(|| PageEvent::FrameAt {
                    frame: frame.target_id.0.clone(),
                    url: frame.url.clone(),
                })
            });
            take!(self.changed, e => {
                let target = &e.target_info;
                match self.cross_site.get_mut(&target.target_id) {
                    Some(stood) if *stood != target.url => {
                        stood.clone_from(&target.url);
                        Some(PageEvent::FrameAt {
                            frame: target.target_id.0.clone(),
                            url: target.url.clone(),
                        })
                    }
                    _ => None,
                }
            });
            take!(self.sent, e => {
                let id = e.request_id.inner().clone();
                self.asked.insert(id.clone());
                if e.r#type == Some(network::ResourceType::Document)
                    && e.frame_id.as_ref() == Some(&main)
                {
                    // Its last hop's address, when redirected.
                    self.documents.insert(id.clone(), e.request.url.clone());
                }
                let sent = PageEvent::RequestSent {
                    id: id.clone(),
                    url: e.request.url.clone(),
                    kind: e.r#type.as_ref().map(ResourceType::from_cdp),
                    headers: headers_of(e.request.headers.inner()),
                    document: e.document_url.clone(),
                };
                // Sent again by a redirect: the reply that sent it on first.
                Some(match &e.redirect_response {
                    Some(reply) => {
                        self.queued.push_back(sent);
                        PageEvent::RequestRedirected {
                            id,
                            status: status_of(reply.status),
                            headers: headers_of(reply.headers.inner()),
                        }
                    }
                    None => sent,
                })
            });
            take!(self.received, e => {
                self.received(&e);
                None::<PageEvent>
            });
            take!(self.data, e => self.came(e.request_id.inner()));
            take!(self.finished, e => Some(self.finished(&e)));
            take!(self.failed, e => {
                self.failure(&e);
                None::<PageEvent>
            });
            take!(self.elsewhere_received, e => {
                if self.asked.contains(e.request_id.inner()) {
                    self.received(&e);
                }
                None::<PageEvent>
            });
            take!(self.elsewhere_data, e => if self.asked.contains(e.request_id.inner()) {
                self.came(e.request_id.inner())
            } else {
                None
            });
            take!(self.elsewhere_finished, e => if self.asked.contains(e.request_id.inner()) {
                Some(self.finished(&e))
            } else {
                None
            });
            take!(self.elsewhere_failed, e => {
                if self.asked.contains(e.request_id.inner()) {
                    self.failure(&e);
                }
                None::<PageEvent>
            });
            take!(self.parsed, _e => Some(PageEvent::DomContentLoaded));
            take!(self.loaded, _e => Some(PageEvent::Loaded));
            take!(self.stopped, e => (e.frame_id == main).then_some(PageEvent::NavigationEnded));
            if ended {
                // The page's session is gone.
                return Poll::Ready(None);
            }
            return Poll::Pending;
        }
    }
}

impl Stream for Events {
    type Item = PageEvent;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<PageEvent>> {
        self.get_mut().next_ready(cx)
    }
}

/// The events of `page`, of `browser`, from now on.
pub(crate) async fn page_events(
    page: &chromey::Page,
    browser: &chromey::Browser,
) -> chromey::Result<PageEvents> {
    let main = page
        .mainframe()
        .await?
        .ok_or_else(|| chromey::error::CdpError::msg("page has no main frame"))?;
    let events = Events {
        main,
        started: page.event_listener().await?,
        requested: page.event_listener().await?,
        navigated: page.event_listener().await?,
        sent: page.event_listener().await?,
        received: page.event_listener().await?,
        data: page.event_listener().await?,
        finished: page.event_listener().await?,
        failed: page.event_listener().await?,
        elsewhere_received: browser.event_listener().await?,
        elsewhere_data: browser.event_listener().await?,
        elsewhere_finished: browser.event_listener().await?,
        elsewhere_failed: browser.event_listener().await?,
        parsed: page.event_listener().await?,
        loaded: page.event_listener().await?,
        stopped: page.event_listener().await?,
        detached: page.event_listener().await?,
        attached: page.event_listener().await?,
        changed: browser.event_listener().await?,
        destroyed: browser.event_listener().await?,
        cross_site: HashMap::new(),
        replies: Replies::default(),
        documents: HashMap::new(),
        asked: HashSet::new(),
        queued: VecDeque::new(),
    };
    let (tell, told) = mpsc::unbounded_channel();
    let reading = AbortOnDrop(tokio::spawn(read(events, tell)));
    let told = futures::stream::unfold((told, reading), |(mut told, reading)| async move {
        let event = told.recv().await?;
        Some((event, (told, reading)))
    });
    Ok(told.boxed())
}

/// Read `events` as the browser tells them into `tell`, until they end or no one hears them.
async fn read(mut events: Events, tell: mpsc::UnboundedSender<PageEvent>) {
    while let Some(event) = events.next().await {
        if tell.send(event).is_err() {
            return;
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/page/events.rs"]
mod tests;
