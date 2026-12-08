//! A local HTTPS endpoint that records what a client puts on the wire.

mod frames;
mod hello;

use std::net::{IpAddr, Ipv4Addr};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::{self, pki_types};

use self::frames::Frame;
pub use self::frames::{Preface, Request};
pub use self::hello::{Hello, parse as parse_hello};
use crate::interfaces::bundle::{Http2, Transport};

/// One request as it arrived, with what its connection said first.
#[derive(Debug, Clone)]
pub struct Captured {
    /// The connection's TLS ClientHello.
    pub hello: Hello,
    /// The connection's HTTP/2 preface.
    pub preface: Preface,
    /// The request's HEADERS.
    pub request: Request,
}

impl Captured {
    /// The connection's fingerprint, as identities record it.
    pub fn transport(&self) -> Transport {
        Transport {
            tls: self.hello.clone(),
            http2: Http2 {
                settings: self.preface.settings.clone(),
                window_update: self.preface.window_update.unwrap_or_default(),
                pseudo_header_order: self.request.pseudo_header_order(),
                headers_priority: self.request.priority,
            },
        }
    }
}

/// The answer to one request.
#[derive(Debug, Clone, Default)]
pub struct Reply {
    /// Its headers besides `:status`, in order.
    pub headers: Vec<(String, String)>,
    /// Its body.
    pub body: Vec<u8>,
}

type Replier = Arc<dyn Fn(&Request) -> Reply + Send + Sync>;

/// The local HTTPS endpoint (see the module).
#[derive(Debug)]
pub struct Endpoint {
    /// The port it listens on.
    pub port: u16,
    requests: mpsc::UnboundedReceiver<Captured>,
    server: JoinHandle<()>,
}

impl Endpoint {
    /// Listen on `127.0.0.1`, on a port of the system's choosing, answering every request with what
    /// `reply` makes of it.
    ///
    /// # Errors
    /// [`std::io::Error`] when no port can be bound, or its certificate or TLS settings cannot be
    /// made.
    pub async fn start(
        reply: impl Fn(&Request) -> Reply + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        Self::start_on(Ipv4Addr::LOCALHOST.into(), reply).await
    }

    pub(crate) async fn start_on(
        bind: IpAddr,
        reply: impl Fn(&Request) -> Reply + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind((bind, 0)).await?;
        let port = listener.local_addr()?.port();
        let acceptor = acceptor()?;
        let (tx, requests) = mpsc::unbounded_channel();
        let reply: Replier = Arc::new(reply);
        // Aborted with the server task: no connection outlives it ([`crate::net::accept::serve`]).
        let server = tokio::spawn(crate::net::accept::serve(
            listener,
            "capture endpoint",
            // It answers whoever connects: nothing it does goes out through a step's exit.
            None,
            move |stream| {
                let (acceptor, tx, reply) = (acceptor.clone(), tx.clone(), reply.clone());
                async move {
                    // A client may open a connection and drop it; only what reaches a request is
                    // reported.
                    let _ = serve(stream, acceptor, tx, reply).await;
                }
            },
        ));
        Ok(Self {
            port,
            requests,
            server,
        })
    }

    /// The next request any connection made.
    pub async fn next(&mut self) -> Option<Captured> {
        self.requests.recv().await
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn acceptor() -> std::io::Result<TlsAcceptor> {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])
        .map_err(std::io::Error::other)?;
    let key = pki_types::PrivateKeyDer::Pkcs8(cert.signing_key.serialize_der().into());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(std::io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], key)
        .map_err(std::io::Error::other)?;
    config.alpn_protocols = vec![b"h2".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(config)))
}

async fn serve(
    stream: TcpStream,
    acceptor: TlsAcceptor,
    tx: mpsc::UnboundedSender<Captured>,
    reply: Replier,
) -> std::io::Result<()> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut tls = acceptor
        .accept(Recording {
            inner: stream,
            seen: Some(seen.clone()),
        })
        .await?;
    // The handshake is over: what was read until now is the client's first flight, the ClientHello
    // its first record.
    tls.get_mut().0.seen = None;
    let raw = std::mem::take(&mut *seen.lock().expect("seen lock"));
    let hello = hello::parse(&raw).ok_or_else(|| std::io::Error::other("no ClientHello"))?;

    let mut preface = [0u8; frames::PREFACE.len()];
    tls.read_exact(&mut preface).await?;
    if preface != frames::PREFACE {
        return Err(std::io::Error::other("not HTTP/2"));
    }
    // The server's SETTINGS (none changed), before anything is answered.
    tls.write_all(&frames::settings(false)).await?;
    let mut conn = frames::Connection::default();
    loop {
        let frame = frames::read(&mut tls).await?;
        let first = matches!(frame, Frame::Headers(_));
        match frame {
            Frame::Settings { ack: false, values } => {
                conn.settings(values);
                tls.write_all(&frames::settings(true)).await?;
            }
            Frame::WindowUpdate {
                stream: 0,
                increment,
            } => conn.window_update(increment),
            Frame::Headers(block) | Frame::Continuation(block) => {
                let Some(request) = conn.block(block, first).map_err(std::io::Error::other)? else {
                    continue;
                };
                let stream = request.stream;
                let answer = reply(&request);
                let captured = Captured {
                    hello: hello.clone(),
                    preface: conn.preface(),
                    request,
                };
                if tx.send(captured).is_err() {
                    return Ok(());
                }
                tls.write_all(&conn.answer(stream, &answer.headers, &answer.body))
                    .await?;
            }
            Frame::GoAway => return Ok(()),
            _ => {}
        }
        tls.flush().await?;
    }
}

/// The TCP stream, keeping a copy of what is read while `seen` is set.
struct Recording {
    inner: TcpStream,
    seen: Option<Arc<Mutex<Vec<u8>>>>,
}

impl AsyncRead for Recording {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let poll = Pin::new(&mut self.inner).poll_read(cx, buf);
        if let Some(seen) = &self.seen {
            seen.lock()
                .expect("seen lock")
                .extend_from_slice(&buf.filled()[before..]);
        }
        poll
    }
}

impl AsyncWrite for Recording {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}
