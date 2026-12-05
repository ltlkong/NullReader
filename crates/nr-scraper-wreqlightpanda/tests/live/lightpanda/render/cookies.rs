//! A step's cookies as a page in Lightpanda sends them, given to its page as the light engine gives
//! them (`LightRenderer`).

use std::sync::{Arc, Mutex};

use nr_scraper::interfaces::bundle::{Cookie, SameSite};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::*;

/// The page, on the cookies' host: it loads a script from a subdomain.
const PAGE_URL: &str = "http://nr-cookies.test/";

/// The script, on a subdomain of the cookies' host.
const SCRIPT_URL: &str = "http://sub.nr-cookies.test/s.js";

const PAGE: &str = "<!DOCTYPE html><html><head>\
    <script src=\"http://sub.nr-cookies.test/s.js\"></script></head><body>cookies</body></html>";

/// Each address asked for, with the `Cookie` header it came with.
type Asked = Arc<Mutex<Vec<(String, String)>>>;

/// A stand-in for the light engine's relay that answers [`PAGE_URL`] and [`SCRIPT_URL`] itself,
/// recording what each request carried.
async fn site(host: &str) -> (String, Asked) {
    let listener = TcpListener::bind("0.0.0.0:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Asked::default();
    let seen = asked.clone();
    tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            tokio::spawn(answer(conn, seen.clone()));
        }
    });
    (format!("http://{host}:{port}"), asked)
}

async fn answer(mut conn: TcpStream, asked: Asked) {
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
    let cookie = text
        .lines()
        .find_map(|l| {
            let (name, value) = l.split_once(':')?;
            name.trim()
                .eq_ignore_ascii_case("cookie")
                .then(|| value.trim().to_string())
        })
        .unwrap_or_default();
    asked.lock().unwrap().push((target.clone(), cookie));
    let (kind, body) = match target.as_str() {
        PAGE_URL => ("text/html", PAGE),
        _ => ("text/javascript", ""),
    };
    let reply = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: {kind}\r\ncontent-length: {}\r\n\
         connection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = conn.write_all(reply.as_bytes()).await;
}

/// Live check against a running Lightpanda, the relay reached by it as `NR_LIGHTPANDA_SMOKE_RELAY`.
#[tokio::test]
#[ignore = "needs a running Lightpanda"]
async fn lightpanda_cookies() {
    let cdp_url = std::env::var("NR_LIGHTPANDA_SMOKE_CDP").expect("NR_LIGHTPANDA_SMOKE_CDP");
    let host = std::env::var("NR_LIGHTPANDA_SMOKE_RELAY").expect("NR_LIGHTPANDA_SMOKE_RELAY");
    let (proxy, asked) = site(&host).await;
    let cookie = |name: &str, host_only: bool| Cookie {
        name: name.into(),
        value: "1".into(),
        domain: "nr-cookies.test".into(),
        host_only,
        path: "/".into(),
        expires: None,
        secure: false,
        http_only: false,
        same_site: Some(SameSite::Lax),
    };
    let cookies = [cookie("domain", false), cookie("host", true)];
    let lightpanda = renderer(&cdp_url, 1);
    let mut page = lightpanda.open(request(&proxy, &cookies)).await.unwrap();
    assert!(loaded(&mut page, PAGE_URL).await);
    let sent = |url: &str| {
        let asked = asked.lock().unwrap();
        let (_, cookie) = asked
            .iter()
            .find(|(target, _)| target == url)
            .unwrap_or_else(|| panic!("{url} was not asked for: {asked:?}"));
        let mut names: Vec<String> = cookie
            .split("; ")
            .filter(|c| !c.is_empty())
            .map(str::to_string)
            .collect();
        names.sort();
        names
    };
    println!("cookies sent: {:?}", asked.lock().unwrap());
    assert_eq!(sent(PAGE_URL), ["domain=1", "host=1"]);
    assert_eq!(sent(SCRIPT_URL), ["domain=1"]);
    page.close().await;
}
