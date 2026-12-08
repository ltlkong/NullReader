use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use futures::future::BoxFuture;
use futures::stream::BoxStream;
use http::{HeaderMap, HeaderName, HeaderValue, Method, header};
use tokio::time::Instant;

use crate::interfaces::bundle::{BrowserIdentity, SessionState};
use crate::interfaces::{FetchContext, ScrapeError};

/// Response body as it downloads.
pub type BodyStream = BoxStream<'static, Result<Bytes, ScrapeError>>;

/// The client's own headers for one request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientHeaders(pub Vec<(HeaderName, Option<HeaderValue>)>);

/// Who a request is made for, which decides the headers the client writes itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requester {
    /// The client navigating to the URL itself, as the browser it impersonates does when the
    /// address is typed in.
    Navigation,
    /// A page the renderer runs: [`HttpRequest::headers`] are the page's, and the client writes
    /// only the headers [`is_client_header`] names, plus its transport headers and cookies.
    Page,
}

/// One request on a session.
#[derive(Debug, Clone)]
pub struct HttpRequest {
    /// Its HTTP method.
    pub method: Method,
    /// The address it goes to.
    pub url: String,
    /// The requester's headers, without the ones the client writes itself ([`is_client_header`],
    /// transport headers, `Cookie`).
    pub headers: HeaderMap,
    /// The client's own headers and the order of all of them, composed by the light engine for the
    /// identity the session presents before the request reaches the client.
    pub client_headers: ClientHeaders,
    /// What it sends, if anything.
    pub body: Option<Bytes>,
    /// Cookies the requester holds itself (name, value), sent with the session's own to the
    /// request's host.
    pub cookies: Vec<(String, String)>,
    /// Who it is made for.
    pub requester: Requester,
    /// It goes out only on a connection already open to its address: with none open (the proxy or
    /// the site closed the one kept), nothing is sent and it fails as
    /// [`crate::interfaces::NetError::NotKept`]. A warm route's document (2026-12-07).
    pub kept_only: bool,
}

impl HttpRequest {
    /// The client's own GET of `url`, as a browser's navigation.
    pub fn navigation(url: &str) -> Self {
        Self {
            method: Method::GET,
            url: url.to_string(),
            headers: HeaderMap::new(),
            client_headers: ClientHeaders::default(),
            body: None,
            cookies: Vec::new(),
            requester: Requester::Navigation,
            kept_only: false,
        }
    }
}

/// The response as the client received it, redirects followed, body not yet read.
pub struct HttpResponse {
    /// Its HTTP status.
    pub status: u16,
    /// Its headers.
    pub headers: HeaderMap,
    /// URL after redirects.
    pub final_url: String,
    /// When the response headers arrived.
    pub headers_at: Instant,
    /// The decoded body as it downloads, whole however large: no client caps it. Its size is
    /// bounded by the step's traffic, its time by the step's deadline.
    pub body: BodyStream,
}

impl std::fmt::Debug for HttpResponse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HttpResponse")
            .field("status", &self.status)
            .field("headers", &self.headers)
            .field("final_url", &self.final_url)
            .field("headers_at", &self.headers_at)
            .finish_non_exhaustive()
    }
}

/// Headers that say who the client is, which it writes on every request whoever makes it.
pub fn is_client_header(name: &HeaderName) -> bool {
    let name = name.as_str();
    name == header::USER_AGENT.as_str()
        || name == header::ACCEPT_LANGUAGE.as_str()
        || name == header::ACCEPT_ENCODING.as_str()
        || name == "sec-ch-ua"
        || name.starts_with("sec-ch-ua-")
}

/// One step's HTTP identity: the browser it presents, the step's proxy, one cookie jar and the
/// step's deadline, shared by every request of the step, on one visitor's [`Connections`].
#[async_trait]
pub trait HttpSession: Send + Sync + 'static {
    /// Send `req`, following redirects inside the client, and return the final response as soon as
    /// its status and headers are known.
    ///
    /// # Errors
    /// [`ScrapeError::Network`] when the exchange fails on its way.
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, ScrapeError>;

    /// Everything the session holds now, for a session bundle.
    ///
    /// # Errors
    /// [`ScrapeError::Engine`] when a cookie of the jar cannot be said whole.
    fn state(&self) -> Result<SessionState, ScrapeError>;

    /// The cookies of its jar it sends with a request to `url` now, each its name and value.
    ///
    /// # Errors
    /// [`ScrapeError::Engine`] when `url` does not parse or a cookie of the jar cannot be said.
    fn cookies_for(&self, url: &str) -> Result<Vec<(String, String)>, ScrapeError>;
}

/// One visitor's connections: those its requests go out on and the TLS sessions they resume, its
/// own and no other visitor's, as one browser profile's (2026-12-07). A connection stays
/// open while the proxy and the site keep it. Whose connections a step goes out on is the light
/// engine's choice.
pub trait Connections: Send + Sync + 'static {
    /// A session on these connections presenting `identity` (one [`HttpClient::presents`]
    /// accepts) with the headers each request brings ([`HttpRequest::client_headers`]), the step's
    /// proxy (`ctx.proxy()`) and its session bundle's cookies (`ctx.session`), every request
    /// bounded by `ctx.deadline`.
    ///
    /// # Errors
    /// [`ScrapeError::Failed`] when the client cannot present `identity`, cannot hold a cookie of
    /// the bundle, or the step's proxy is not one it can use
    /// ([`crate::interfaces::helpers::proxy_url`]).
    fn session(
        &self,
        ctx: &FetchContext,
        identity: &BrowserIdentity,
    ) -> Result<Arc<dyn HttpSession>, ScrapeError>;

    /// What they hold, in bytes, at most: what the engine keeps of them is bounded by it
    /// ([`nr_shared::held::weigh`]).
    fn bytes(&self) -> u64;

    /// Resolves once none of them is open (at once while none is): each closed by its proxy or
    /// its site, or failed, as its connection tells its own end, never found by a timer or by
    /// sending on it. It holds none of them open. A warm state lasts until then.
    fn closed(&self) -> BoxFuture<'static, ()>;
}

/// An HTTP client: makes each visitor's connections.
pub trait HttpClient: Send + Sync + 'static {
    /// Whether the client can present this browser exactly.
    fn presents(&self, identity: &BrowserIdentity) -> bool;

    /// A new visitor's connections: none open, and no TLS session to resume.
    ///
    /// # Errors
    /// [`ScrapeError::Engine`] when its tool cannot make them.
    fn connections(&self) -> Result<Arc<dyn Connections>, ScrapeError>;
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/tool/http.rs"]
mod tests;
