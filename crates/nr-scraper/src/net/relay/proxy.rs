//! One render's relay: a listener on its own port, the proxy protocol from `http_mitm_proxy`, and
//! every request answered here.

use std::convert::Infallible;
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bytes::{Bytes, BytesMut};
use futures::{Stream, StreamExt};
use http::{Request, Response, StatusCode};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use http_mitm_proxy::MitmProxy;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use nr_shared::error::chain;
use nr_shared::site::request_address;
use tokio::net::TcpListener;
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::ca::Mitm;
use super::handled::{Did, Handled};
use super::headers::{page_cookies, request_headers, response_headers};
use super::{Document, is_document, kind_of};
use crate::engine::live::{DocumentResponse, PageEvent, PageEvents};
use crate::engine::requests::PagePolicy;
use crate::engine::requests::{
    Asked, Decision, Held, ReadCookies, Refused, RequestPolicy, Served, reply_body,
};
use crate::interfaces::helpers::AbortOnDrop;
use crate::interfaces::tool::{ClientHeaders, HttpRequest, HttpSession, Requester};
use crate::interfaces::{NetError, ScrapeError, Traffic};
use crate::judge::{Ended, Listing, RequestKind};
use crate::net::accept::BrowserAddress;

/// A render's relay, listening while this lives. Dropping it closes the listener and its
/// connections; anything still asked of it is answered `502` without reaching the session.
pub(crate) struct OpenRelay {
    addr: SocketAddr,
    stop: CancellationToken,
    render: Arc<Render>,
    events: Option<mpsc::UnboundedReceiver<PageEvent>>,
    _accept: AbortOnDrop<()>,
}

impl OpenRelay {
    /// The proxy address to give the renderer.
    pub(crate) fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Before the page is read: fail every request of the page's on its way, as the site or the
    /// exit would (`502`), one sent or one the relay is still deciding; and hold every request the
    /// page asks from now until the read is answered (the [`Reading`] returned is dropped then),
    /// so the page is read as it stands. A request so held is neither sent nor answered: it goes
    /// as one asked then once the page goes on ([`Self::go_on`]), else never.
    pub(crate) fn cut(&self) -> Reading<'_> {
        let mut cut = self.render.cut.lock().expect("cut lock");
        cut.reading = true;
        cut.token.cancel();
        cut.token = CancellationToken::new();
        Reading {
            render: &self.render,
        }
    }

    /// The page goes on after its reads: what it asked while it was read is let go.
    pub(crate) fn go_on(&self) {
        self.render.went_on.send_modify(|n| *n += 1);
    }

    /// Each request sent for the page as it goes and as it ends (taken once).
    pub(crate) fn events(&mut self) -> PageEvents {
        let mut events = self
            .events
            .take()
            .expect("the relay's events are taken once");
        Box::pin(futures::stream::poll_fn(move |cx| events.poll_recv(cx)))
    }

    /// The page's own events (`told`, its renderer's), each document its main frame commits taken
    /// as it is heard.
    pub(crate) fn following(
        &self,
        told: impl Stream<Item = PageEvent> + Send + 'static,
    ) -> PageEvents {
        let landing = self.render.landing.clone();
        Box::pin(told.inspect(move |event| {
            if let PageEvent::Committed { url, .. } = event {
                landing.lock().expect("landing lock").committed(url);
            }
        }))
    }

    /// Whether the site answered the document of the main frame's at `url` that is on its way: not
    /// one the relay answered itself, or that failed on its way.
    pub(crate) fn site_answered(&self, url: &str) -> bool {
        self.render
            .landing
            .lock()
            .expect("landing lock")
            .answered(url)
    }

    /// The reply of the document the page's main frame committed last, of the commits heard
    /// ([`Self::following`]).
    pub(crate) fn landed(&self) -> DocumentResponse {
        self.render
            .landing
            .lock()
            .expect("landing lock")
            .landed
            .clone()
    }
}

impl Drop for OpenRelay {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

/// A read of the page under way, from its cut ([`OpenRelay::cut`]) until this is dropped: what the
/// page asks meanwhile is held.
#[must_use = "what the page asks is held only while its read lasts"]
pub(crate) struct Reading<'a> {
    render: &'a Render,
}

impl Drop for Reading<'_> {
    fn drop(&mut self) {
        self.render.cut.lock().expect("cut lock").reading = false;
    }
}

/// What the page's requests go with as they are asked ([`OpenRelay::cut`]).
struct Cut {
    /// Cancelled when what is on its way is cut, then replaced for the requests asked after.
    token: CancellationToken,
    /// The page is read now: what it asks is held.
    reading: bool,
}

/// What a request the page asks now does.
enum Goes {
    /// It goes on, failed by this cut once it comes.
    On(CancellationToken),
    /// The page is read now: it is held until the page goes on.
    Held(Held),
}

/// A request the engine was told was sent. It is told ended once, or failed when dropped untold, so
/// a page never waits for a request the relay answers no more.
struct Told {
    events: mpsc::UnboundedSender<PageEvent>,
    /// Until it is told ended.
    id: Option<String>,
}

impl Told {
    /// Tell the engine the request's reply, answered `status` with `headers`, began to bring its
    /// body: its first bytes came from the site.
    fn began(&self, status: u16, headers: &http::HeaderMap) {
        if let Some(id) = &self.id {
            let _ = self.events.send(PageEvent::ReplyBegan {
                id: id.clone(),
                status: Some(status),
                headers: headers.clone(),
            });
        }
    }

    /// Tell the engine the request ended so.
    fn ended(mut self, ended: Ended) {
        if let Some(id) = self.id.take() {
            let _ = self.events.send(PageEvent::RequestEnded { id, ended });
        }
    }
}

impl Drop for Told {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            let _ = self.events.send(PageEvent::RequestEnded {
                id,
                ended: Ended::failed(false),
            });
        }
    }
}

/// The reply of the document the page's main frame shows.
struct Landing {
    /// The reply of the document it committed last.
    landed: DocumentResponse,
    /// A document the main frame asked for, sent through the session, until it is committed.
    on_its_way: Option<Navigation>,
}

/// A document of the main frame's on its way.
struct Navigation {
    /// The request, as the engine was told it.
    id: String,
    /// Its address as asked, without its fragment: the page commits it there.
    asked: Url,
    /// Its reply, once the site answered it.
    answer: Option<DocumentResponse>,
}

impl Landing {
    /// The main frame asked for the document at `asked`, sent as request `id`.
    fn sent(&mut self, id: &str, asked: &Url) {
        self.on_its_way = Some(Navigation {
            id: id.to_string(),
            asked: request_address(asked.clone()),
            answer: None,
        });
    }

    /// Request `id` ended so: when it is the document on its way, answered, its reply is what the
    /// page stands on once it commits it.
    fn ended(&mut self, id: &str, ended: &Ended) {
        let Some(navigation) = self.on_its_way.as_mut().filter(|n| n.id == id) else {
            return;
        };
        navigation.answer =
            ended
                .status
                .zip(ended.from.clone())
                .map(|(status, url)| DocumentResponse {
                    status,
                    headers: ended.headers.clone(),
                    url,
                });
        if navigation.answer.is_none() {
            self.on_its_way = None;
        }
    }

    /// Whether the document of the main frame's on its way at `url` (the fragment aside) was
    /// answered by the site, not by the relay itself (refused, held, cut, or failed on its way:
    /// [`Ended::failed`]).
    fn answered(&self, url: &str) -> bool {
        let Ok(url) = Url::parse(url).map(request_address) else {
            return false;
        };
        self.on_its_way
            .as_ref()
            .is_some_and(|n| n.answer.is_some() && n.asked == url)
    }

    /// The main frame committed a document at `url`.
    fn committed(&mut self, url: &str) {
        let Ok(url) = Url::parse(url).map(request_address) else {
            return;
        };
        let committed = self
            .on_its_way
            .take_if(|n| n.answer.is_some() && n.asked == url);
        if let Some(answer) = committed.and_then(|n| n.answer) {
            self.landed = answer;
        }
    }
}

/// What one render's requests are answered from.
struct Render {
    session: Arc<dyn HttpSession>,
    /// The step's traffic: what it has left bounds a request's upload.
    traffic: Traffic,
    /// The context the session is: what the page brings, it brings.
    context: String,
    document_url: Url,
    /// Until the renderer has loaded it.
    document: Mutex<Option<Document>>,
    /// The reply of the document the page's main frame shows.
    landing: Arc<Mutex<Landing>>,
    stop: CancellationToken,
    /// What the page's requests are cut by, and whether it is read now.
    cut: Mutex<Cut>,
    /// The page's goings on after its reads ([`OpenRelay::go_on`]), by number: what it asked while
    /// it was read is let go at the next.
    went_on: watch::Sender<u64>,
    events: mpsc::UnboundedSender<PageEvent>,
    requests: AtomicU64,
    /// What is done with each of the page's requests.
    policy: Arc<PagePolicy>,
    /// The step's exit, kept out of what is logged.
    exit: Option<String>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "a render's parts, each its own: no group of them travels together"
)]
pub(super) async fn open(
    mitm: Arc<Mitm>,
    host: IpAddr,
    renderer: BrowserAddress,
    session: Arc<dyn HttpSession>,
    traffic: Traffic,
    context: String,
    exit: Option<&str>,
    document: Document,
    landed: DocumentResponse,
    policy: Arc<PagePolicy>,
) -> std::io::Result<OpenRelay> {
    let listener = TcpListener::bind((host, 0)).await?;
    let addr = listener.local_addr()?;
    let stop = CancellationToken::new();
    let (events, received) = mpsc::unbounded_channel();
    let render = Arc::new(Render {
        session,
        traffic,
        context,
        document_url: document.url.clone(),
        document: Mutex::new(Some(document)),
        landing: Arc::new(Mutex::new(Landing {
            landed,
            on_its_way: None,
        })),
        stop: stop.clone(),
        cut: Mutex::new(Cut {
            token: CancellationToken::new(),
            reading: false,
        }),
        went_on: watch::Sender::new(0),
        events,
        requests: AtomicU64::new(0),
        policy,
        exit: exit.map(str::to_string),
    });
    let accept = tokio::spawn(accept(listener, renderer, mitm, render.clone()));
    Ok(OpenRelay {
        addr,
        stop,
        render,
        events: Some(received),
        _accept: AbortOnDrop(accept),
    })
}

/// Serve every connection the renderer (from `renderer` alone) opens until the render ends (the
/// task is aborted).
async fn accept(
    listener: TcpListener,
    renderer: BrowserAddress,
    mitm: Arc<Mitm>,
    render: Arc<Render>,
) {
    let service = service_fn(move |req| {
        let render = render.clone();
        async move { Ok::<_, Infallible>(render.answer(req).await) }
    });
    crate::net::accept::serve(listener, "relay", Some(renderer), move |stream| {
        let service = MitmProxy::wrap_service(mitm.clone(), service.clone());
        async move {
            // A connection ends however the renderer ends it.
            let _ = http1::Builder::new()
                .serve_connection(TokioIo::new(stream), service)
                .with_upgrades()
                .await;
        }
    })
    .await;
}

fn status(code: StatusCode) -> Response<Full<Bytes>> {
    let mut resp = Response::new(Full::new(Bytes::new()));
    *resp.status_mut() = code;
    resp
}

impl Render {
    async fn answer(&self, req: Request<Incoming>) -> Response<Full<Bytes>> {
        let (parts, body) = req.into_parts();
        // Proxy requests carry absolute addresses (tunnelled ones are made absolute with the
        // tunnel's host).
        let target = parts.uri.to_string();
        let mut handled = Handled::new(&parts.method, &target, &self.stop, self.exit.as_deref());
        if self.stop.is_cancelled() {
            handled.failed(502, "render over", None);
            return status(StatusCode::BAD_GATEWAY);
        }
        let Ok(url) = Url::parse(&target) else {
            handled.failed(400, "not a web address", None);
            return status(StatusCode::BAD_REQUEST);
        };
        if !matches!(url.scheme(), "http" | "https") {
            handled.failed(400, "not a web address", None);
            return status(StatusCode::BAD_REQUEST);
        }
        if is_document(&parts.method, &url, &self.document_url)
            && let Some(document) = self.take_document()
        {
            handled.kind(RequestKind::Document);
            handled.did(Did::Fetched);
            handled.answered(document.status.as_u16(), document.body.len(), "answered");
            let mut resp = Response::new(Full::new(document.body));
            *resp.status_mut() = document.status;
            *resp.headers_mut() = document.headers;
            return resp;
        }
        let (named, main_frame) = kind_of(&url, &parts.headers);
        let kind = self.policy.kind(named, &parts.headers);
        handled.kind(kind);
        let id = self.requests.fetch_add(1, Ordering::Relaxed).to_string();
        // Asked while the page is read: held, nothing done with it, until the page goes on; let
        // go, it is a request asked then.
        let mut released = false;
        let mut cut = loop {
            match self.goes(&id) {
                Goes::On(cut) => break cut,
                Goes::Held(held) => {
                    handled.did(Did::Held);
                    if !self.let_go(held).await {
                        return self.over(&mut handled).await;
                    }
                    released = true;
                }
            }
        };
        // An upload the step cannot afford to send is not read past what it has left.
        let left = self.traffic.left().map_or(usize::MAX, |left| {
            usize::try_from(left).unwrap_or(usize::MAX)
        });
        let body = match Limited::new(body, left).collect().await {
            Ok(body) => body.to_bytes(),
            Err(err) if err.is::<LengthLimitError>() => {
                handled.failed(502, "its body is more than the step's traffic left", None);
                return status(StatusCode::BAD_GATEWAY);
            }
            Err(err) => {
                handled.failed(400, "its body not read", Some(chain(&*err).to_string()));
                return status(StatusCode::BAD_REQUEST);
            }
        };
        let carried = (!body.is_empty()).then_some(body);
        let asked = Asked {
            id: Some(&id),
            method: parts.method.as_str(),
            url: url.as_str(),
            kind,
            main_frame,
            headers: &parts.headers,
            body: carried.as_deref(),
            context: &self.context,
        };
        // What the reply brings, read by the policy once it came.
        let reply = Arc::new(OnceLock::new());
        let did = match self
            .policy
            .decide(
                asked,
                Some(reply_body(&reply)),
                Some(self.cookies(&url, &parts.headers)),
            )
            .await
        {
            // Nothing sent and nothing told, so it is no activity of the page's.
            Decision::Refuse(
                refused @ (Refused::Unread | Refused::Media | Refused::Vendor | Refused::OtherSite),
            ) => {
                handled.did(Did::Refused(refused));
                handled.answered(403, 0, "refused by the relay");
                return status(StatusCode::FORBIDDEN);
            }
            Decision::Refuse(refused @ (Refused::Blocked | Refused::Unparsable)) => {
                handled.did(Did::Refused(refused));
                handled.answered(502, 0, "refused by the relay");
                return status(StatusCode::BAD_GATEWAY);
            }
            Decision::Hold(held) => {
                // Sent once an act lets it go; else never answered while the render lasts.
                handled.did(Did::Held);
                if !self.let_go(held).await {
                    return self.over(&mut handled).await;
                }
                cut = self.cut.lock().expect("cut lock").token.clone();
                Did::Released
            }
            // Cut while the relay decided it: failed as what is on its way, neither given nor
            // sent.
            Decision::Serve(_) | Decision::Send if cut.is_cancelled() => {
                handled.failed(502, "cut", None);
                return status(StatusCode::BAD_GATEWAY);
            }
            Decision::Serve(served) => {
                handled.id(&id);
                handled.did(Did::Given);
                handled.answered(200, served.body.len(), "answered");
                return self.serve(id, kind, &url, &parts.headers, served);
            }
            Decision::Send if released => Did::Released,
            Decision::Send => Did::Sent,
        };
        handled.id(&id);
        handled.did(did);
        // The main frame's own document: what the page stands on once it commits it.
        let navigation = (kind == RequestKind::Document && main_frame).then(|| id.clone());
        if let Some(id) = &navigation {
            self.landing.lock().expect("landing lock").sent(id, &url);
        }
        let told = self.told_sent(id, &url, kind, &parts.headers);
        let req = HttpRequest {
            method: parts.method,
            url: target,
            cookies: page_cookies(&parts.headers),
            headers: request_headers(&parts.headers),
            client_headers: ClientHeaders::default(),
            body: carried.clone(),
            requester: Requester::Page,
            kept_only: false,
        };
        // The page's answer, and how the request ended: with the site's reply, or failed.
        let (resp, ended) = tokio::select! {
            () = self.stop.cancelled() => {
                handled.failed(502, "render over", None);
                (status(StatusCode::BAD_GATEWAY), Ended::failed(false))
            }
            () = cut.cancelled() => {
                handled.failed(502, "cut", None);
                (status(StatusCode::BAD_GATEWAY), Ended::failed(false))
            }
            sent = self.send(req, kind, &told) => match sent {
                Ok(Came { answer, ended, head_at }) => {
                    handled.head(head_at);
                    let bytes = ended.body.as_ref().map_or(0, Bytes::len);
                    let replied = ended.status.unwrap_or_default();
                    if let Some(body) = &ended.body {
                        let _ = reply.set(body.clone());
                    }
                    if let Some(resp) = answer {
                        handled.answered(replied, bytes, "answered");
                        (resp, ended)
                    } else {
                        handled.answered(replied, bytes, "kept out, a vendor's script");
                        (status(StatusCode::FORBIDDEN), ended)
                    }
                }
                Err(err) => {
                    let reset = matches!(err, ScrapeError::Network { kind: NetError::Reset, .. });
                    let how = if reset { "reset" } else { "failed" };
                    handled.failed(502, how, Some(chain(&err).to_string()));
                    (status(StatusCode::BAD_GATEWAY), Ended::failed(reset))
                }
            },
        };
        if let Some(id) = &navigation {
            self.landing.lock().expect("landing lock").ended(id, &ended);
        }
        told.ended(ended);
        resp
    }

    /// What request `id`, asked now, does: it goes on, failed by the cut in force; or, while the
    /// page is read, it is held until the page goes on, and the engine is told it held (and let
    /// go), as a list's next part is.
    fn goes(&self, id: &str) -> Goes {
        let cut = self.cut.lock().expect("cut lock");
        if !cut.reading {
            return Goes::On(cut.token.clone());
        }
        let _ = self.events.send(PageEvent::RequestHeld { id: id.to_string() });
        let lets_go = self.went_on.subscribe();
        let after = *lets_go.borrow();
        let (events, id) = (self.events.clone(), id.to_string());
        Goes::Held(Held::new(
            lets_go,
            after,
            Box::new(move |_| {
                let _ = events.send(PageEvent::RequestReleased { id });
            }),
        ))
    }

    /// Whether `held` is let go while the render lasts.
    async fn let_go(&self, held: Held) -> bool {
        tokio::select! {
            () = self.stop.cancelled() => false,
            released = held.released() => released,
        }
    }

    /// The answer of a request held until the render was over: none the page reads.
    async fn over(&self, handled: &mut Handled<'_>) -> Response<Full<Bytes>> {
        self.stop.cancelled().await;
        handled.failed(502, "render over", None);
        status(StatusCode::BAD_GATEWAY)
    }

    /// Tell the engine the request `id` for `url` was sent: what is returned tells it ended.
    fn told_sent(
        &self,
        id: String,
        url: &Url,
        kind: RequestKind,
        headers: &http::HeaderMap,
    ) -> Told {
        let _ = self.events.send(PageEvent::RequestSent {
            id: id.clone(),
            url: url.to_string(),
            kind,
            headers: headers.clone(),
            document: Some(self.document_url.to_string()),
            listing: Listing::Clear,
        });
        Told {
            events: self.events.clone(),
            id: Some(id),
        }
    }

    /// What reads the cookies a request to `url` goes with.
    fn cookies(&self, url: &Url, headers: &http::HeaderMap) -> ReadCookies {
        let (page, session, address) =
            (page_cookies(headers), self.session.clone(), url.to_string());
        Box::new(move || {
            let cookies = match session.cookies_for(&address) {
                Ok(jar) => Some(page.iter().cloned().chain(jar).collect()),
                Err(err) => {
                    tracing::debug!(%address, error = %chain(&err), "cookies not read");
                    None
                }
            };
            Box::pin(std::future::ready(cookies))
        })
    }

    /// Answer a request with what the store gave (`served`), nothing sent.
    fn serve(
        &self,
        id: String,
        kind: RequestKind,
        url: &Url,
        headers: &http::HeaderMap,
        served: Served,
    ) -> Response<Full<Bytes>> {
        self.policy.given(&served);
        let told = self.told_sent(id, url, kind, headers);
        told.ended(Ended {
            headers: served.headers.clone(),
            body: Some(served.body.clone()),
            ..Ended::answered(StatusCode::OK.as_u16())
        });
        let mut resp = Response::new(Full::new(served.body));
        *resp.headers_mut() = served.headers;
        resp
    }

    fn take_document(&self) -> Option<Document> {
        self.document.lock().expect("document lock").take()
    }

    /// The session's reply to `req`, a request of `kind`, read as it comes: the engine is told its
    /// first bytes came (`told`), as a browser tells them, though the page gets the reply only
    /// whole.
    ///
    /// A script whose text is an anti-bot vendor's is kept from the page as soon as what came of it
    /// says so ([`PagePolicy::keeps_out`]), and read no further: what came is searched each time it
    /// has grown past twice what was searched before, and once whole (so a script's bytes are
    /// searched fewer than three times over).
    async fn send(
        &self,
        req: HttpRequest,
        kind: RequestKind,
        told: &Told,
    ) -> Result<Came, ScrapeError> {
        let resp = self.session.send(req).await?;
        let head_at = resp.headers_at;
        let status_code = StatusCode::from_u16(resp.status)
            .map_err(|e| ScrapeError::engine("response status", e))?;
        let mut body = BytesMut::new();
        let mut searched = 0;
        let mut kept_out = false;
        let mut stream = resp.body;
        while let Some(chunk) = stream.next().await {
            let chunk = chunk?;
            if body.is_empty() && !chunk.is_empty() {
                told.began(resp.status, &resp.headers);
            }
            body.extend_from_slice(&chunk);
            if body.len() > 2 * searched {
                searched = body.len();
                kept_out = self.policy.keeps_out(kind, &body);
                if kept_out {
                    break;
                }
            }
        }
        if !kept_out && searched < body.len() {
            kept_out = self.policy.keeps_out(kind, &body);
        }
        let body = body.freeze();
        let answer = (!kept_out).then(|| {
            let mut out = Response::new(Full::new(body.clone()));
            *out.status_mut() = status_code;
            *out.headers_mut() = response_headers(&resp.headers);
            out
        });
        let ended = Ended {
            headers: resp.headers,
            from: Some(resp.final_url),
            body: Some(body),
            ..Ended::answered(resp.status)
        };
        Ok(Came {
            answer,
            ended,
            head_at,
        })
    }
}

/// What the session's reply to a request comes to.
struct Came {
    /// The page's answer; `None`: the reply is an anti-bot vendor's script, kept from the page.
    answer: Option<Response<Full<Bytes>>>,
    /// How the request ended: with the site's reply, its body as far as it was read.
    ended: Ended,
    /// When the reply's head came.
    head_at: Instant,
}
