use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use nr_scraper::engine::light::LightRenderer;
use nr_scraper::engine::light::{RenderPage, RenderRequest, Renderer};
use nr_scraper::engine::live::PageEvent;
use nr_scraper::interfaces::bundle::{Cookie, SameSite};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

use super::*;

mod cookies;
mod events;

/// The page the stand-in relay answers itself, with a button, a field, a choice and an element the
/// page adds later.
const VERBS: &str = "<!DOCTYPE html><html><body style='height:5000px'>\
    <button id=b onclick=\"this.textContent='clicked'\">b</button>\
    <input id=i onkeydown=\"this.dataset.key=event.key\">\
    <select id=s onchange=\"this.dataset.chose=this.value\">\
    <option value=US>US</option><option value=DE>DE</option></select>\
    <script>setTimeout(()=>document.body.append(Object.assign(\
    document.createElement('p'),{id:'late'})),300);\
    document.body.dataset.seen=typeof window.__nrMark+' '+typeof window.__nrPage\
    </script></body></html>";

/// The address the stand-in relay answers [`VERBS`] at.
const VERBS_URL: &str = "http://nr-smoke.test/verbs";

/// The bench origin's page.
const BENCH_URL: &str = "http://nr-bench-origin/page.html";

/// A stand-in for the light engine's relay.
async fn relay(host: &str) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let seen = asked.clone();
    tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            tokio::spawn(forward(conn, seen.clone()));
        }
    });
    (format!("http://{host}:{port}"), asked)
}

/// One proxy connection: its request's head read, answered or sent on.
async fn forward(mut conn: TcpStream, asked: Arc<Mutex<Vec<String>>>) {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match conn.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let line = text.lines().next().unwrap_or_default().to_string();
    let mut parts = line.split(' ');
    let (method, target) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    asked.lock().unwrap().push(format!("{method} {target}"));
    if target == VERBS_URL {
        let reply = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\n\
             connection: close\r\n\r\n{VERBS}",
            VERBS.len()
        );
        let _ = conn.write_all(reply.as_bytes()).await;
        return;
    }
    let Some(rest) = target.strip_prefix("http://") else {
        let _ = conn
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n")
            .await;
        return;
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let path = if path.is_empty() { "/" } else { path };
    let address = if authority.contains(':') {
        authority.to_string()
    } else {
        format!("{authority}:80")
    };
    let Ok(mut origin) = TcpStream::connect(address).await else {
        let _ = conn
            .write_all(b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\n\r\n")
            .await;
        return;
    };
    // One request a connection: the origin closes it after its reply.
    let mut sent = format!("{}\r\n", line.replacen(target, path, 1));
    for header in text.lines().skip(1).take_while(|l| !l.is_empty()) {
        let name = header.split(':').next().unwrap_or("").to_ascii_lowercase();
        if !matches!(
            name.as_str(),
            "connection" | "proxy-connection" | "keep-alive"
        ) {
            sent.push_str(header);
            sent.push_str("\r\n");
        }
    }
    sent.push_str("connection: close\r\n\r\n");
    if origin.write_all(sent.as_bytes()).await.is_err() {
        return;
    }
    let _ = tokio::io::copy_bidirectional(&mut conn, &mut origin).await;
}

/// Navigate to `url` and follow the page's events until its document's load: true when it came.
async fn loaded(page: &mut Box<dyn RenderPage>, url: &str) -> bool {
    let mut events = page.events().await.unwrap();
    page.goto(url).await.unwrap();
    let until = Instant::now() + Duration::from_secs(10);
    while let Ok(Some(event)) = tokio::time::timeout_at(until, events.next()).await {
        if matches!(event, PageEvent::Loaded) {
            return true;
        }
    }
    false
}

/// A renderer of `tabs` tabs: its sampler on a given machine of as many cores.
fn renderer(cdp_url: &str, tabs: usize) -> LightRenderer {
    LightRenderer::new(
        Lightpanda::new(Config {
            cdp_url: cdp_url.to_string(),
        }),
        &nr_shared::machine::Machine::of(1 << 30, tabs)
            .sampler()
            .unwrap(),
    )
}

/// Who the pages are told they are shown by: the light engine's built-in identity.
static IDENTITY: std::sync::LazyLock<
    std::sync::Arc<nr_scraper::interfaces::bundle::BrowserIdentity>,
> = std::sync::LazyLock::new(nr_scraper::engine::light::built_in_identity);

fn request<'a>(proxy: &'a str, cookies: &'a [Cookie]) -> RenderRequest<'a> {
    RenderRequest {
        proxy,
        cookies,
        // The live pages are plain HTTP's.
        origin: "http://nr-cookies.test",
        identity: &IDENTITY,
        deadline: Instant::now() + Duration::from_secs(30),
    }
}

/// Live check against a running Lightpanda through a relay stand-in.
#[tokio::test]
#[ignore = "needs a running Lightpanda"]
async fn lightpanda_smoke() {
    let cdp_url = std::env::var("NR_LIGHTPANDA_SMOKE_CDP").expect("NR_LIGHTPANDA_SMOKE_CDP");
    let host = std::env::var("NR_LIGHTPANDA_SMOKE_RELAY").expect("NR_LIGHTPANDA_SMOKE_RELAY");
    let (proxy, asked) = relay(&host).await;
    let cookies = [Cookie {
        name: "nr".into(),
        value: "smoke".into(),
        domain: "nr-bench-origin".into(),
        host_only: true,
        path: "/".into(),
        expires: None,
        secure: false,
        http_only: false,
        same_site: Some(SameSite::Lax),
    }];

    let one = renderer(&cdp_url, 1);
    let mut page = one.open(request(&proxy, &cookies)).await.unwrap();
    page.add_page_script("globalThis.__nrPage = 1")
        .await
        .unwrap();
    page.add_world_script("globalThis.__nrMark = 1")
        .await
        .unwrap();
    assert!(loaded(&mut page, BENCH_URL).await);
    let html = String::from_utf8_lossy(&page.html("null").await.unwrap().0).into_owned();
    assert!(
        html.contains("<title>Lighthouse"),
        "{}",
        &html[..html.len().min(500)]
    );
    assert_eq!(page.url().await.unwrap().as_deref(), Some(BENCH_URL));
    assert_eq!(page.evaluate("typeof __nrMark").await.unwrap(), "number");
    assert_eq!(page.evaluate("typeof __nrPage").await.unwrap(), "undefined");
    assert_eq!(page.evaluate("document.cookie").await.unwrap(), "nr=smoke");
    let through = format!("GET {BENCH_URL}");
    assert!(
        asked.lock().unwrap().contains(&through),
        "the page went through the relay"
    );
    let first = one.connection().get().await.unwrap().generation();
    page.close().await;
    verbs(&one, request(&proxy, &[])).await;
    assert_eq!(one.connection().get().await.unwrap().generation(), first);

    let two = renderer(&cdp_url, 2);
    let mut a = two.open(request(&proxy, &[])).await.unwrap();
    let mut b = two.open(request(&proxy, &[])).await.unwrap();
    let (la, lb) = tokio::join!(loaded(&mut a, BENCH_URL), loaded(&mut b, VERBS_URL));
    assert!(la && lb, "both pages loaded at once: {la} {lb}");
    assert!(
        String::from_utf8_lossy(&a.html("null").await.unwrap().0)
            .into_owned()
            .contains("<title>Lighthouse")
    );
    assert!(
        String::from_utf8_lossy(&b.html("null").await.unwrap().0)
            .into_owned()
            .contains("<select id=\"s\"")
    );
    a.close().await;
    b.close().await;
}

/// Each of the adaptor's operations on [`VERBS`], in a page opened right after the last one on its
/// connection was closed, and what it did.
async fn verbs(lightpanda: &LightRenderer, open: RenderRequest<'_>) {
    let mut page = lightpanda.open(open).await.unwrap();
    page.add_page_script("globalThis.__nrPage = 1")
        .await
        .unwrap();
    page.add_world_script("globalThis.__nrMark = 1")
        .await
        .unwrap();
    assert!(loaded(&mut page, VERBS_URL).await);
    let read = |what: &'static str| {
        let page = &page;
        async move { page.evaluate(what).await.unwrap() }
    };
    assert_eq!(read("document.body.dataset.seen").await, "undefined number");
    page.wait_for("#late", Instant::now() + Duration::from_secs(5))
        .await
        .unwrap();
    page.select_option("#s", "DE").await.unwrap();
    assert_eq!(
        read("document.getElementById('s').dataset.chose").await,
        "DE"
    );
    page.click("#b").await.unwrap();
    assert_eq!(
        read("document.getElementById('b').textContent").await,
        "clicked"
    );
    page.read("document.getElementById('i').focus(), true")
        .await
        .unwrap();
    page.press("Enter").await.unwrap();
    assert_eq!(
        read("document.getElementById('i').dataset.key").await,
        "Enter"
    );
    page.type_text("ab").await.unwrap();
    assert_eq!(read("document.getElementById('i').value").await, "ab");
    page.pointer_move(10.0, 10.0).await.unwrap();
    page.wheel(100.0, 100.0, 0.0, 600.0).await.unwrap();
    assert_eq!(read("scrollY").await, 600);
    page.close().await;
}
