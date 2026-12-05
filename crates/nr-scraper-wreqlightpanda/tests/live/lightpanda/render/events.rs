//! What wakes the light engine's readiness in Lightpanda.

#![expect(
    clippy::disallowed_methods,
    reason = "a live test, on a real browser's time: no scraper's path"
)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use nr_scraper::engine::light::Renderer;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

use super::{renderer, request};

/// The test's site, which only the stand-in relay answers.
const ORIGIN: &str = "http://nr-events.test";

/// The page: a script by markup, one its inline script adds, one the site refuses.
const PAGE: &str = "<!DOCTYPE html><html><head><script src=\"/markup.js\"></script></head>\
    <body><div id=out>sent</div><div id=data></div>\
    <script>var s = document.createElement('script'); s.src = '/inserted.js'; \
    document.head.appendChild(s);</script>\
    <script src=\"/missing.js\"></script></body></html>";

const MARKUP: &str = "document.documentElement.setAttribute('data-markup', 'ran');";

/// Draws, asks for data, draws it, and draws once more a timer later.
const INSERTED: &str = "document.getElementById('out').textContent = 'drawn by inserted';\
    fetch('/data').then(function (r) { return r.text(); }).then(function (t) {\
      document.getElementById('data').textContent = t;\
      setTimeout(function () { var p = document.createElement('p'); p.id = 'late';\
        p.textContent = 'late'; document.body.appendChild(p); }, 300);\
    });";

/// Each address of the site: its path, how late it is answered (ms), its status, its type and its
/// body.
const REPLIES: &[(&str, u64, u16, &str, &str)] = &[
    ("/page", 0, 200, "text/html", PAGE),
    ("/markup.js", 300, 200, "text/javascript", MARKUP),
    ("/inserted.js", 600, 200, "text/javascript", INSERTED),
    ("/data", 400, 200, "text/plain", "data drawn"),
    ("/missing.js", 0, 404, "text/plain", "not found"),
];

/// Run in the isolated world of each document.
const MEASURE: &str = r"(() => {
  if (window !== window.top || globalThis.__nrEvents) return;
  const seen = [];
  let waiters = [];
  const name = (n) =>
    n.nodeType === 1 ? n.localName + (n.id ? '#' + n.id : '') : n.nodeType === 3 ? '#text ' + n.data : n.nodeName;
  const note = (what) => {
    seen.push(what);
    const due = waiters;
    waiters = [];
    for (const w of due) w();
  };
  const fired = (e) => {
    const out = document.getElementById('out');
    note(e.type + ' ' + e.target.src + ' out=' + (out ? out.textContent : '-'));
  };
  new MutationObserver((records) => {
    for (const r of records) {
      if (r.type === 'childList') {
        for (const n of r.addedNodes) {
          note('added ' + name(n) + ' to ' + name(r.target));
          if (n.nodeType === 1 && n.localName === 'script') {
            n.addEventListener('load', fired);
            n.addEventListener('error', fired);
          }
        }
      } else if (r.type === 'attributes') {
        note('attribute ' + r.attributeName + ' of ' + name(r.target));
      } else {
        note('text of ' + name(r.target.parentNode));
      }
    }
  }).observe(document, { subtree: true, childList: true, characterData: true, attributes: true });
  Object.defineProperty(globalThis, '__nrEvents', {
    value: (v) => new Promise((resolve) => {
      const answer = () => resolve(seen.slice(v));
      if (seen.length > v) answer(); else waiters.push(answer);
    }),
  });
})();";

/// A stand-in for the light engine's relay that answers [`REPLIES`] itself, each its delay late,
/// and refuses anything else.
async fn site(host: &str) -> (String, Arc<Mutex<Vec<(Instant, String)>>>) {
    let listener = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let replied = Arc::new(Mutex::new(Vec::new()));
    let log = replied.clone();
    tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            tokio::spawn(answer(conn, log.clone()));
        }
    });
    (format!("http://{host}:{port}"), replied)
}

async fn answer(mut conn: TcpStream, replied: Arc<Mutex<Vec<(Instant, String)>>>) {
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        match conn.read(&mut buf).await {
            Ok(0) | Err(_) => return,
            Ok(n) => head.extend_from_slice(&buf[..n]),
        }
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let target = text.split(' ').nth(1).unwrap_or_default().to_string();
    let path = target.strip_prefix(ORIGIN).unwrap_or(&target);
    let Some((_, late, status, kind, body)) = REPLIES.iter().find(|r| r.0 == path) else {
        let _ = conn
            .write_all(
                b"HTTP/1.1 502 Bad Gateway\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
            )
            .await;
        return;
    };
    // The site's own slowness.
    tokio::time::sleep(Duration::from_millis(*late)).await;
    let reply = format!(
        "HTTP/1.1 {status} X\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = conn.write_all(reply.as_bytes()).await;
    replied
        .lock()
        .unwrap()
        .push((Instant::now(), format!("replied {path} {status}")));
}

/// Live check against a running Lightpanda (as `lightpanda_smoke`).
#[tokio::test]
#[ignore = "needs a running Lightpanda"]
async fn lightpanda_events() {
    let cdp_url = std::env::var("NR_LIGHTPANDA_SMOKE_CDP").expect("NR_LIGHTPANDA_SMOKE_CDP");
    let host = std::env::var("NR_LIGHTPANDA_SMOKE_RELAY").expect("NR_LIGHTPANDA_SMOKE_RELAY");
    let (proxy, replied) = site(&host).await;
    let lightpanda = renderer(&cdp_url, 1);
    let mut page = lightpanda.open(request(&proxy, &[])).await.unwrap();
    page.add_world_script(MEASURE).await.unwrap();
    let started = Instant::now();
    page.goto(&format!("{ORIGIN}/page")).await.unwrap();
    let until = started + Duration::from_secs(10);
    // Each item the isolated world saw, with when its answer came.
    let mut seen: Vec<(Instant, String)> = Vec::new();
    while !seen.iter().any(|(_, s)| s.starts_with("added p#late")) {
        let asked = format!("globalThis.__nrEvents ? __nrEvents({}) : null", seen.len());
        let answer = tokio::time::timeout_at(until, page.evaluate(&asked))
            .await
            .unwrap_or_else(|_| panic!("no more came; seen {seen:?}"))
            .unwrap();
        let items = answer
            .as_array()
            .unwrap_or_else(|| panic!("the world script is not there: {answer}"));
        let at = Instant::now();
        seen.extend(items.iter().map(|i| (at, i.as_str().unwrap().to_string())));
    }
    let mut timeline = replied.lock().unwrap().clone();
    timeline.extend(seen.iter().cloned());
    timeline.sort_by_key(|(at, _)| *at);
    for (at, what) in &timeline {
        println!(
            "EVENTS {:>5} ms {what}",
            at.duration_since(started).as_millis()
        );
    }
    let has = |what: &str| seen.iter().any(|(_, s)| s.starts_with(what));
    assert!(has("added #text drawn by inserted to div#out"), "{seen:?}");
    assert!(has("added #text data drawn to div#data"), "{seen:?}");
    assert!(has(&format!("load {ORIGIN}/markup.js")), "{seen:?}");
    assert!(
        has(&format!("load {ORIGIN}/inserted.js out=drawn by inserted")),
        "{seen:?}"
    );
    assert!(has(&format!("error {ORIGIN}/missing.js")), "{seen:?}");
    page.close().await;
}
