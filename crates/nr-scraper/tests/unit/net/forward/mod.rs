//! Forwarders on loopback sockets, in front of a fake upstream proxy.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::prelude::{BASE64_STANDARD, Engine as _};
use nr_shared::model::{FailureReason, ProxyKind, ProxyRef};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::time::Instant;

use super::*;
use crate::interfaces::NetError;

/// What the fake upstream does with each request.
#[derive(Clone, Copy)]
enum Answer {
    /// `200` to a `CONNECT`, then echoes what comes through the tunnel.
    Tunnel,
    /// This status, no body.
    Status(u16),
    /// Takes the request and never answers.
    Silent,
    /// A whole response with a body, to an absolute-form request.
    Page,
}

struct FakeUpstream {
    addr: SocketAddr,
    /// The request heads it received, in order.
    heads: Arc<Mutex<Vec<String>>>,
    connections: Arc<AtomicUsize>,
    received: Arc<Notify>,
    _task: AbortOnDrop<()>,
}

impl FakeUpstream {
    async fn start(answer: Answer) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let heads = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        let received = Arc::new(Notify::new());
        let (h, c, r) = (heads.clone(), connections.clone(), received.clone());
        let task = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                c.fetch_add(1, Ordering::SeqCst);
                let (h, r) = (h.clone(), r.clone());
                tokio::spawn(async move {
                    let head = read_head(&mut stream).await;
                    h.lock().unwrap().push(head);
                    r.notify_one();
                    match answer {
                        Answer::Tunnel => {
                            stream
                                .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                                .await
                                .unwrap();
                            let mut buf = [0u8; 1024];
                            while let Ok(n) = stream.read(&mut buf).await {
                                if n == 0 || stream.write_all(&buf[..n]).await.is_err() {
                                    break;
                                }
                            }
                        }
                        Answer::Status(status) => {
                            let line = format!(
                                "HTTP/1.1 {status} Upstream Says\r\ncontent-length: 0\r\n\r\n"
                            );
                            let _ = stream.write_all(line.as_bytes()).await;
                        }
                        Answer::Silent => std::future::pending::<()>().await,
                        Answer::Page => {
                            let _ = stream
                                .write_all(
                                    b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nX-Upstream: yes\r\nConnection: close\r\n\r\nhello",
                                )
                                .await;
                        }
                    }
                });
            }
        });
        Self {
            addr,
            heads,
            connections,
            received,
            _task: AbortOnDrop(task),
        }
    }

    fn proxy(&self, credentials: &str) -> ProxyRef {
        ProxyRef {
            id: "isp".into(),
            kind: ProxyKind::Isp,
            sticky_ms: None,
            url: Some(format!("http://{credentials}@{}", self.addr)),
            market: None,
            place: None,
            group: None,
            exit_ip: None,
            token: None,
        }
    }

    fn heads(&self) -> Vec<String> {
        self.heads.lock().unwrap().clone()
    }
}

async fn read_head(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte).await {
            Ok(1) => head.push(byte[0]),
            _ => break,
        }
    }
    String::from_utf8_lossy(&head).into_owned()
}

/// Everything the forwarder sends until it closes the connection.
async fn until_closed(stream: &mut TcpStream) -> String {
    let mut out = Vec::new();
    let _ = stream.read_to_end(&mut out).await;
    String::from_utf8_lossy(&out).into_owned()
}

/// The time a leasing step has left.
const STEP: Duration = Duration::from_secs(30);

/// Forwarders on loopback, for a browser this process started.
fn forwarders() -> Forwarders {
    Forwarders::on(BrowserAddress::default())
}

fn lease(forwarders: &Forwarders, proxy: &ProxyRef) -> Forwarded {
    forwarders
        .browser_proxy(Some(proxy), Instant::now() + STEP)
        .unwrap()
        .unwrap()
        .forwarded
        .unwrap()
}

async fn client(forwarded: &Forwarded) -> TcpStream {
    let server = forwarded.server();
    let addr = server.strip_prefix("http://").unwrap();
    TcpStream::connect(addr).await.unwrap()
}

fn basic(credentials: &str) -> String {
    format!("Basic {}", BASE64_STANDARD.encode(credentials))
}

fn header<'a>(head: &'a str, name: &str) -> Vec<&'a str> {
    head.lines()
        .filter_map(|l| l.split_once(':'))
        .filter(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim())
        .collect()
}

#[tokio::test]
async fn a_tunnel_carries_the_upstreams_credentials_not_the_browsers() {
    let upstream = FakeUpstream::start(Answer::Tunnel).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("us%40er:pa%3Ass"));
    assert!(forwarded.server().starts_with("http://127.0.0.1:"));
    let mut browser = client(&forwarded).await;
    browser
        .write_all(
            b"CONNECT site.example:443 HTTP/1.1\r\nHost: site.example:443\r\n\
              Proxy-Authorization: Basic YnJvd3Nlcjpvd24=\r\nUser-Agent: Browser-a\r\n\r\n",
        )
        .await
        .unwrap();
    let answer = read_head(&mut browser).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    browser.write_all(b"client hello").await.unwrap();
    let mut echoed = [0u8; 12];
    browser.read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, b"client hello", "bytes pass both ways untouched");

    let heads = upstream.heads();
    assert_eq!(heads.len(), 1);
    assert!(
        heads[0].starts_with("CONNECT site.example:443 HTTP/1.1\r\n"),
        "{}",
        heads[0]
    );
    assert_eq!(
        header(&heads[0], "proxy-authorization"),
        [basic("us@er:pa:ss")]
    );
    assert_eq!(
        header(&heads[0], "user-agent"),
        ["Browser-a"],
        "the browser's own"
    );
    assert_eq!(header(&heads[0], "host"), ["site.example:443"]);
}

#[tokio::test]
async fn a_plain_http_request_is_passed_on_with_the_upstreams_credentials() {
    let upstream = FakeUpstream::start(Answer::Page).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
    let mut browser = client(&forwarded).await;
    browser
        .write_all(
            b"GET http://site.example/a?b=1 HTTP/1.1\r\nHost: site.example\r\n\
              Proxy-Authorization: Basic YnJvd3Nlcjpvd24=\r\nX-Page-Header: Kept\r\n\
              Connection: close\r\n\r\n",
        )
        .await
        .unwrap();
    let answer = until_closed(&mut browser).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert!(
        answer.contains("X-Upstream: yes"),
        "header case kept: {answer}"
    );
    assert!(answer.ends_with("hello"));

    let heads = upstream.heads();
    assert!(
        heads[0].starts_with("GET http://site.example/a?b=1 HTTP/1.1\r\n"),
        "absolute form, as a proxy takes it: {}",
        heads[0]
    );
    assert!(heads[0].contains("X-Page-Header: Kept"), "{}", heads[0]);
    assert_eq!(header(&heads[0], "proxy-authorization"), [basic("user:pw")]);
}

#[tokio::test]
async fn requests_that_are_not_a_proxys_are_refused_and_go_nowhere() {
    let upstream = FakeUpstream::start(Answer::Page).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
    for request in [
        "GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        "GET https://site.example/ HTTP/1.1\r\nHost: site.example\r\n\r\n",
        "CONNECT /path HTTP/1.1\r\nHost: site.example\r\n\r\n",
        "CONNECT site.example HTTP/1.1\r\nHost: site.example\r\n\r\n",
    ] {
        let mut browser = client(&forwarded).await;
        browser.write_all(request.as_bytes()).await.unwrap();
        let answer = until_closed(&mut browser).await;
        assert!(answer.starts_with("HTTP/1.1 400"), "{request:?}: {answer}");
    }
    assert_eq!(upstream.connections.load(Ordering::SeqCst), 0);
}

const CONNECT: &[u8] = b"CONNECT site.example:443 HTTP/1.1\r\nHost: site.example:443\r\n\r\n";
const PLAIN: &[u8] = b"GET http://site.example/ HTTP/1.1\r\nHost: site.example\r\n\r\n";

/// The failure a navigation to `url` would report, as a step failure.
fn reported(forwarded: &Forwarded, url: &str, since: Instant) -> Option<FailureReason> {
    let err = forwarded.failure_for(url, since)?;
    let at = crate::judge::outcome::Attempt {
        used_proxy: true,
        exit_seed: true,
        ..Default::default()
    };
    let failure = err.failure(at);
    Some(failure.reason)
}

#[tokio::test]
async fn an_unreachable_upstream_closes_with_nothing_sent_and_is_recorded() {
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = closed.local_addr().unwrap();
    drop(closed);
    let proxy = ProxyRef {
        id: "isp".into(),
        kind: ProxyKind::Isp,
        sticky_ms: None,
        url: Some(format!("http://u:p@{addr}")),
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: None,
    };
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &proxy);
    let since = Instant::now();
    for request in [CONNECT, PLAIN] {
        let mut browser = client(&forwarded).await;
        browser.write_all(request).await.unwrap();
        assert_eq!(until_closed(&mut browser).await, "", "nothing sent");
    }
    for url in ["https://site.example/x", "http://site.example/"] {
        assert_eq!(
            reported(&forwarded, url, since),
            Some(FailureReason::ProxyUnavailable),
            "{url}"
        );
    }
    assert_eq!(
        forwarded
            .failure_for("https://other.example/", since)
            .map(|e| e.to_string()),
        None,
        "only for the target it was for"
    );
}

#[tokio::test]
async fn rejected_credentials_close_with_nothing_sent_and_are_recorded() {
    let upstream = FakeUpstream::start(Answer::Status(407)).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("user:wrong"));
    let since = Instant::now();
    for request in [CONNECT, PLAIN] {
        let mut browser = client(&forwarded).await;
        browser.write_all(request).await.unwrap();
        assert_eq!(until_closed(&mut browser).await, "", "nothing sent");
    }
    let err = forwarded
        .failure_for("https://site.example/", since)
        .unwrap();
    assert!(
        matches!(err, ScrapeError::Network { kind: NetError::ProxyUnavailable, ref message, .. } if message.contains("407")),
        "{err:?}"
    );
    assert_eq!(
        reported(&forwarded, "http://site.example/", since),
        Some(FailureReason::ProxyUnavailable)
    );
}

#[tokio::test]
async fn an_unanswered_connect_closes_at_the_steps_deadline_and_is_recorded() {
    let upstream = FakeUpstream::start(Answer::Silent).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
    let since = Instant::now();
    let mut browser = client(&forwarded).await;
    browser.write_all(CONNECT).await.unwrap();
    upstream.received.notified().await;
    // The CONNECT is with the upstream, which keeps quiet.
    tokio::time::pause();
    tokio::time::advance(STEP + Duration::from_secs(1)).await;
    assert_eq!(until_closed(&mut browser).await, "", "nothing sent");
    assert_eq!(
        reported(&forwarded, "https://site.example/", since),
        Some(FailureReason::ProxyUnavailable)
    );
}

#[tokio::test]
async fn a_connect_waits_for_the_latest_deadline_of_the_steps_served() {
    let upstream = FakeUpstream::start(Answer::Silent).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
    // The page is taken for a later step, with more time.
    forwarded.serves_until(Instant::now() + 3 * STEP);
    let since = Instant::now();
    let mut browser = client(&forwarded).await;
    browser.write_all(CONNECT).await.unwrap();
    upstream.received.notified().await;
    tokio::time::pause();
    tokio::time::advance(STEP + Duration::from_secs(1)).await;
    tokio::task::yield_now().await;
    assert_eq!(
        reported(&forwarded, "https://site.example/", since),
        None,
        "the first step's deadline does not end it"
    );
    tokio::time::advance(2 * STEP).await;
    assert_eq!(until_closed(&mut browser).await, "", "nothing sent");
    assert_eq!(
        reported(&forwarded, "https://site.example/", since),
        Some(FailureReason::ProxyUnavailable)
    );
}

#[tokio::test]
async fn the_proxys_refusal_is_passed_to_the_browser_as_a_refused_destination() {
    let upstream = FakeUpstream::start(Answer::Status(403)).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
    let since = Instant::now();
    let mut browser = client(&forwarded).await;
    browser.write_all(CONNECT).await.unwrap();
    let answer = until_closed(&mut browser).await;
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer}");
    assert_eq!(
        reported(&forwarded, "https://site.example/", since),
        Some(FailureReason::ProxyConnect)
    );
    let later = Instant::now();
    assert!(
        forwarded
            .failure_for("https://site.example/", later)
            .is_none(),
        "only what happened since"
    );
}

/// A gateway's error at the tunnel is the site not reached through the exit, the step held up there,
/// not the proxy's refusal of it: read as the light clients read it (`tunnel_answer`).
#[tokio::test]
async fn a_gateways_error_at_the_tunnel_is_the_site_not_reached() {
    for status in [502, 503, 504] {
        let upstream = FakeUpstream::start(Answer::Status(status)).await;
        let forwarders = forwarders();
        let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
        let since = Instant::now();
        let mut browser = client(&forwarded).await;
        browser.write_all(CONNECT).await.unwrap();
        let answer = until_closed(&mut browser).await;
        assert!(
            answer.starts_with(&format!("HTTP/1.1 {status}")),
            "{answer}"
        );
        assert_eq!(
            reported(&forwarded, "https://site.example/", since),
            Some(FailureReason::Connect),
            "{status}"
        );
    }
}

/// A step watching its way to a site stands at its exit while the upstream holds the tunnel there
/// unanswered (2026-12-07: some proxies held `CONNECT` up to 10 s); a tunnel to another site,
/// or opened after its watch was dropped, is none of its.
#[tokio::test]
async fn a_step_watching_its_way_stands_at_its_exit_while_the_upstream_holds_its_tunnel() {
    let upstream = FakeUpstream::start(Answer::Silent).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
    let (notes, other) = (EngineNotes::default(), EngineNotes::default());
    let watch = forwarded
        .watch_way("https://site.example/", &notes)
        .unwrap();
    let _elsewhere = forwarded
        .watch_way("https://other.example/", &other)
        .unwrap();
    assert!(!notes.noted().at_exit(), "no tunnel yet");
    let mut browser = client(&forwarded).await;
    browser.write_all(CONNECT).await.unwrap();
    upstream.received.notified().await;
    assert!(notes.noted().at_exit(), "the upstream holds its tunnel");
    assert!(!other.noted().at_exit(), "another site's way");
    drop(watch);
    let mut again = client(&forwarded).await;
    again.write_all(CONNECT).await.unwrap();
    upstream.received.notified().await;
    assert_eq!(notes.noted().opening_ways, 1, "opened after its watch");
    notes.document_came();
    assert!(!notes.noted().at_exit(), "its document came");
}

/// A tunnel the upstream opens to the site is the watching step's way open (owner, 2026-12-08:
/// its bound at its exit no longer holds); a tunnel it does not open is no way open.
#[tokio::test]
async fn a_tunnel_the_upstream_opens_is_the_watching_steps_way_open() {
    for (answer, opens) in [
        (Answer::Tunnel, true),
        (Answer::Status(403), false),
        (Answer::Status(502), false),
    ] {
        let upstream = FakeUpstream::start(answer).await;
        let forwarders = forwarders();
        let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
        let notes = EngineNotes::default();
        let _watch = forwarded
            .watch_way("https://site.example/", &notes)
            .unwrap();
        let mut browser = client(&forwarded).await;
        browser.write_all(CONNECT).await.unwrap();
        let head = read_head(&mut browser).await;
        let noted = notes.noted();
        assert!(noted.way_asked, "{head}");
        assert_eq!(noted.way_opened, opens, "{head}");
        assert!(!noted.at_exit(), "answered: {head}");
    }
}

#[tokio::test]
async fn forwarders_are_shared_per_upstream_and_close_with_their_last_holder() {
    let upstream = FakeUpstream::start(Answer::Tunnel).await;
    let forwarders = forwarders();
    let a = lease(&forwarders, &upstream.proxy("user:pw"));
    let b = lease(&forwarders, &upstream.proxy("user:pw"));
    let other = lease(&forwarders, &upstream.proxy("user:other"));
    assert_eq!(a.server(), b.server(), "one per upstream");
    assert_ne!(a.server(), other.server(), "credentials are part of it");
    assert_eq!(forwarders.running(), 2);

    let mut tunnel = client(&a).await;
    tunnel.write_all(CONNECT).await.unwrap();
    assert!(read_head(&mut tunnel).await.starts_with("HTTP/1.1 200"));
    drop(a);
    assert_eq!(forwarders.running(), 2, "b still holds it");
    tunnel.write_all(b"ping").await.unwrap();
    let mut echoed = [0u8; 4];
    tunnel.read_exact(&mut echoed).await.unwrap();
    drop(b);
    assert_eq!(forwarders.running(), 1);
    assert_eq!(
        until_closed(&mut tunnel).await,
        "",
        "its tunnels are cut as it closes"
    );
    drop(other);
    assert_eq!(forwarders.running(), 0);
}

#[tokio::test]
async fn a_connection_not_from_the_browser_is_closed_with_nothing_sent() {
    let upstream = FakeUpstream::start(Answer::Tunnel).await;
    // The browser is elsewhere: a connection from loopback is not the browser's.
    let browser = BrowserAddress::new("192.0.2.7".parse().unwrap());
    let forwarders = Forwarders::on(browser.clone());
    let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
    let mut stranger = client(&forwarded).await;
    let _ = stranger.write_all(CONNECT).await;
    assert_eq!(until_closed(&mut stranger).await, "", "nothing answered");
    assert_eq!(
        upstream.connections.load(Ordering::SeqCst),
        0,
        "nothing went out with the upstream's credentials"
    );

    // The browser found again at this address: its connection is taken.
    browser.set(Ipv4Addr::LOCALHOST.into());
    let mut found = client(&forwarded).await;
    found.write_all(CONNECT).await.unwrap();
    let answer = read_head(&mut found).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert_eq!(upstream.connections.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_forwarder_only_ever_connects_to_its_upstream() {
    let upstream = FakeUpstream::start(Answer::Page).await;
    let elsewhere = FakeUpstream::start(Answer::Page).await;
    let forwarders = forwarders();
    let forwarded = lease(&forwarders, &upstream.proxy("user:pw"));
    let target = elsewhere.addr;
    for request in [
        format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"),
        format!(
            "GET http://{target}/ HTTP/1.1\r\nHost: {target}\r\n\
             Proxy-Authorization: {}\r\nConnection: close\r\n\r\n",
            basic("another:upstream")
        ),
    ] {
        let mut browser = client(&forwarded).await;
        browser.write_all(request.as_bytes()).await.unwrap();
        until_closed(&mut browser).await;
    }
    assert_eq!(
        elsewhere.connections.load(Ordering::SeqCst),
        0,
        "what a request names is never connected to"
    );
    let heads = upstream.heads();
    assert_eq!(heads.len(), 2, "both went to the upstream: {heads:?}");
    assert!(heads[0].starts_with(&format!("CONNECT {target} ")));
    assert!(heads[1].starts_with(&format!("GET http://{target}/ ")));
    for head in &heads {
        assert_eq!(header(head, "proxy-authorization"), [basic("user:pw")]);
    }
}

#[test]
fn which_proxies_go_through_a_forwarder() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _inside = rt.enter();
    let forwarders = forwarders();
    let seed = |url: &str| ProxyRef {
        id: "s".into(),
        kind: ProxyKind::Isp,
        sticky_ms: None,
        url: Some(url.into()),
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: None,
    };
    let until = Instant::now() + STEP;
    assert!(
        forwarders.browser_proxy(None, until).unwrap().is_none(),
        "direct"
    );
    let open = forwarders
        .browser_proxy(Some(&seed("http://proxy.example:3128")), until)
        .unwrap()
        .unwrap();
    assert!(
        open.forwarded.is_some(),
        "every http proxy, credentials or not"
    );
    assert!(open.server.starts_with("http://127.0.0.1:"));
    let socks = forwarders
        .browser_proxy(Some(&seed("socks5://proxy.example:1080")), until)
        .unwrap()
        .unwrap();
    assert_eq!(socks.server, "socks5://proxy.example:1080");
    assert!(socks.forwarded.is_none());
    for refused in [
        "socks5://u:p@proxy.example:1080",
        "https://u:p@proxy.example:443",
    ] {
        let Err(ScrapeError::Failed(f)) = forwarders.browser_proxy(Some(&seed(refused)), until)
        else {
            panic!("{refused} must be refused");
        };
        assert_eq!(f.reason, FailureReason::Engine);
    }
}
