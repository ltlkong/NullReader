//! One forwarder: its listener, and the two kinds of request it takes.

use std::sync::Arc;

use bytes::Bytes;
use http::header::{CONNECTION, HOST, PROXY_AUTHORIZATION};
use http::uri::Scheme;
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode, Uri};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::net::{TcpListener, TcpStream};
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;

use super::record::{Failures, UpstreamFailure};
use super::ways::Ways;
use super::{Until, Upstream};
use crate::interfaces::WayOpening;
use crate::net::accept::BrowserAddress;

/// Headers a request or an answer may carry through a forwarder.
const MOST_HEADERS: usize = 1024;

/// A forwarder's upstream, and what it shares with every connection.
pub(super) struct Route {
    pub upstream: Upstream,
    /// The one address a connection is taken from.
    pub browser: BrowserAddress,
    /// The latest deadline of the steps the forwarder served.
    pub until: Arc<Until>,
    pub failures: Arc<Failures>,
    /// The steps watching their way to a site through it.
    pub ways: Arc<Ways>,
    /// Cancelled when the forwarder closes: every connection and tunnel stops.
    pub stop: CancellationToken,
}

type Body = BoxBody<Bytes, hyper::Error>;

/// The browser's connection is closed with nothing sent.
#[derive(Debug)]
struct Closed;

impl std::fmt::Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("closed with nothing sent")
    }
}

impl std::error::Error for Closed {}

/// Take connections until the forwarder closes (its task is aborted, every connection with it:
/// [`crate::net::accept::serve`]).
pub(super) async fn accept(listener: TcpListener, route: Arc<Route>) {
    let browser = route.browser.clone();
    crate::net::accept::serve(listener, "proxy forwarder", Some(browser), move |stream| {
        connection(stream, route.clone())
    })
    .await;
}

async fn connection(stream: TcpStream, route: Arc<Route>) {
    let stop = route.stop.clone();
    let service = service_fn(move |req| handle(req, route.clone()));
    let served = hyper::server::conn::http1::Builder::new()
        .preserve_header_case(true)
        .max_headers(MOST_HEADERS)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    tokio::select! {
        _ = served => {}
        () = stop.cancelled() => {}
    }
}

async fn handle(req: Request<Incoming>, route: Arc<Route>) -> Result<Response<Body>, Closed> {
    if req.method() == Method::CONNECT {
        tunnel(req, &route).await
    } else {
        forward(req, &route).await
    }
}

fn answer(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Empty::new().map_err(|never| match never {}).boxed());
    *response.status_mut() = status;
    response
}

/// A request that is not a proxy's: refused, nothing sent anywhere.
fn not_a_proxy_request() -> Response<Body> {
    let mut response = answer(StatusCode::BAD_REQUEST);
    response
        .headers_mut()
        .insert(CONNECTION, HeaderValue::from_static("close"));
    response
}

/// A `CONNECT`'s target, `host:port` (lower case), when it is one.
fn authority_form(uri: &Uri) -> Option<String> {
    let authority = uri.authority()?;
    let plain = uri.scheme().is_none()
        && uri.path_and_query().is_none()
        && authority.port_u16().is_some()
        && !authority.as_str().contains('@');
    plain.then(|| authority.as_str().to_ascii_lowercase())
}

/// An absolute `http:` request's target, `host:port`, when it is one.
fn absolute_http(uri: &Uri) -> Option<String> {
    if uri.scheme() != Some(&Scheme::HTTP) {
        return None;
    }
    let authority = uri.authority()?;
    if authority.as_str().contains('@') {
        return None;
    }
    let port = authority.port_u16().unwrap_or(80);
    Some(format!("{}:{port}", authority.host()).to_ascii_lowercase())
}

/// The browser's headers as the upstream gets them.
fn upstream_headers(sent: &HeaderMap, upstream: &Upstream) -> HeaderMap {
    let mut headers = sent.clone();
    headers.remove(PROXY_AUTHORIZATION);
    if let Some(authorization) = &upstream.authorization {
        headers.insert(PROXY_AUTHORIZATION, authorization.clone());
    }
    headers
}

/// A tunnel to the target through the upstream.
async fn tunnel(mut req: Request<Incoming>, route: &Route) -> Result<Response<Body>, Closed> {
    let Some(target) = authority_form(req.uri()) else {
        return Ok(not_a_proxy_request());
    };
    let browser = hyper::upgrade::on(&mut req);
    let mut headers = upstream_headers(req.headers(), &route.upstream);
    if !headers.contains_key(HOST) {
        let host = HeaderValue::try_from(target.as_str()).map_err(|_| Closed)?;
        headers.insert(HOST, host);
    }
    let mut connect = Request::new(Empty::<Bytes>::new());
    *connect.method_mut() = Method::CONNECT;
    *connect.uri_mut() = req.uri().clone();
    *connect.headers_mut() = headers;
    // The browser's header case, which hyper keeps among them.
    *connect.extensions_mut() = std::mem::take(req.extensions_mut());
    let deadline = route.until.at();
    // The steps watching their way to the target stand at their exit until the upstream answers;
    // the tunnel it opens is their way open.
    let opening = route.ways.opening(&target);
    let response = match exchange(route, connect, deadline, Some(deadline)).await {
        Ok(response) => response,
        Err(failure) => return Err(failed(route, &target, failure)),
    };
    if response.status() == StatusCode::OK {
        opening.into_iter().for_each(WayOpening::opened);
    } else {
        drop(opening);
    }
    match response.status() {
        StatusCode::OK => {
            let stop = route.stop.clone();
            tokio::spawn(async move {
                let (Ok(browser), Ok(upstream)) =
                    (browser.await, hyper::upgrade::on(response).await)
                else {
                    return;
                };
                let (mut browser, mut upstream) = (TokioIo::new(browser), TokioIo::new(upstream));
                tokio::select! {
                    _ = tokio::io::copy_bidirectional(&mut browser, &mut upstream) => {}
                    () = stop.cancelled() => {}
                }
            });
            Ok(answer(StatusCode::OK))
        }
        StatusCode::PROXY_AUTHENTICATION_REQUIRED => {
            Err(failed(route, &target, UpstreamFailure::CredentialsRejected))
        }
        status => {
            route
                .failures
                .record(&target, UpstreamFailure::Answered(status.as_u16()));
            tracing::debug!(%target, %status, "upstream proxy did not open the tunnel");
            let mut refused = answer(status);
            refused
                .headers_mut()
                .insert(CONNECTION, HeaderValue::from_static("close"));
            Ok(refused)
        }
    }
}

/// An absolute `http:` request passed on to the upstream with its credentials, on a connection of
/// its own, and the upstream's answer back as it came.
async fn forward(mut req: Request<Incoming>, route: &Route) -> Result<Response<Body>, Closed> {
    let Some(target) = absolute_http(req.uri()) else {
        return Ok(not_a_proxy_request());
    };
    *req.headers_mut() = upstream_headers(req.headers(), &route.upstream);
    let connect_by = route.until.at();
    let response = match exchange(route, req, connect_by, None).await {
        Ok(response) => response,
        Err(failure) => return Err(failed(route, &target, failure)),
    };
    if response.status() == StatusCode::PROXY_AUTHENTICATION_REQUIRED {
        return Err(failed(route, &target, UpstreamFailure::CredentialsRejected));
    }
    Ok(response.map(BodyExt::boxed))
}

fn failed(route: &Route, target: &str, failure: UpstreamFailure) -> Closed {
    route.failures.record(target, failure);
    tracing::debug!(%target, ?failure, "upstream proxy failed");
    Closed
}

/// Send `request` to the upstream on a new connection, made by `connect_by`.
async fn exchange<B>(
    route: &Route,
    request: Request<B>,
    connect_by: Instant,
    answer_by: Option<Instant>,
) -> Result<Response<Incoming>, UpstreamFailure>
where
    B: hyper::body::Body + Send + 'static,
    B::Data: Send,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let upstream = &route.upstream;
    let Ok(Ok(tcp)) = timeout_at(
        connect_by,
        TcpStream::connect((upstream.host.as_str(), upstream.port)),
    )
    .await
    else {
        return Err(UpstreamFailure::Unreachable);
    };
    let (mut sender, conn) = hyper::client::conn::http1::Builder::new()
        .preserve_header_case(true)
        .max_headers(MOST_HEADERS)
        .handshake(TokioIo::new(tcp))
        .await
        .map_err(|_| UpstreamFailure::NoAnswer)?;
    let stop = route.stop.clone();
    tokio::spawn(async move {
        tokio::select! {
            _ = conn.with_upgrades() => {}
            () = stop.cancelled() => {}
        }
    });
    let sending = sender.send_request(request);
    let answered = match answer_by {
        Some(at) => timeout_at(at, sending)
            .await
            .map_err(|_| UpstreamFailure::NoAnswer)?,
        None => sending.await,
    };
    answered.map_err(|_| UpstreamFailure::NoAnswer)
}

#[cfg(test)]
#[path = "../../../tests/unit/net/forward/serve.rs"]
mod tests;
