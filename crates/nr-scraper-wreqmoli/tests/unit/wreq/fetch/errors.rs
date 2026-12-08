use super::*;

/// A proxy on loopback that answers whatever comes with `reply`, then closes.
async fn proxy(reply: Vec<&'static [u8]>) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        for part in reply {
            if stream.read(&mut buf).await.unwrap_or(0) == 0 {
                return;
            }
            stream.write_all(part).await.unwrap();
        }
    });
    port
}

/// What the adaptor makes of a request through `proxy`.
async fn through(proxy: &str) -> NetError {
    let client = wreq::Client::builder()
        .proxy(wreq::Proxy::all(proxy).unwrap())
        .build()
        .unwrap();
    let err = client.get("https://a.test/").send().await.unwrap_err();
    match to_scrape_error(err) {
        ScrapeError::Network { kind, message, .. } => {
            println!("{proxy}: {message}");
            kind
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn wreqs_own_proxy_errors() {
    let closed = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    assert_eq!(
        through(&format!("http://127.0.0.1:{closed}")).await,
        NetError::ProxyUnavailable,
        "nothing listens"
    );
    assert_eq!(
        through(&format!("socks5h://127.0.0.1:{closed}")).await,
        NetError::ProxyUnavailable,
        "nothing listens"
    );
    let status = |line: &'static [u8]| vec![line];
    // Only the proxy's own refusal of the destination is `ProxyConnect` (`tunnel_answer`).
    for (answer, kind) in [
        (
            &b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n"[..],
            NetError::ProxyUnavailable,
        ),
        (
            &b"HTTP/1.1 403 Forbidden\r\n\r\n"[..],
            NetError::ProxyConnect,
        ),
        (
            &b"HTTP/1.1 302 Found\r\nLocation: http://blocked.test/\r\n\r\n"[..],
            NetError::ProxyConnect,
        ),
        (
            &b"HTTP/1.1 502 Bad Gateway\r\n\r\n"[..],
            NetError::TunnelGaveUp,
        ),
        (
            &b"HTTP/1.1 503 Service Unavailable\r\n\r\n"[..],
            NetError::TunnelGaveUp,
        ),
        (&b"HTTP/1.1 404 Not Found\r\n\r\n"[..], NetError::Connect),
    ] {
        let port = proxy(status(answer)).await;
        assert_eq!(
            through(&format!("http://127.0.0.1:{port}")).await,
            kind,
            "{}",
            String::from_utf8_lossy(answer)
        );
    }
    // SOCKS5: no authentication, then "connection refused" (5) or "host unreachable" (4) for the
    // destination: the proxy did not reach it.
    for code in [
        b"\x05\x05\x00\x01\0\0\0\0\0\0",
        b"\x05\x04\x00\x01\0\0\0\0\0\0",
    ] {
        let port = proxy(vec![b"\x05\x00", code]).await;
        assert_eq!(
            through(&format!("socks5h://127.0.0.1:{port}")).await,
            NetError::Connect
        );
    }
    // SOCKS5: "connection not allowed by ruleset" (2), the proxy's own refusal.
    let port = proxy(vec![b"\x05\x00", b"\x05\x02\x00\x01\0\0\0\0\0\0"]).await;
    assert_eq!(
        through(&format!("socks5h://127.0.0.1:{port}")).await,
        NetError::ProxyConnect
    );
    // SOCKS5 refusing every authentication method offered.
    let port = proxy(vec![b"\x05\xff"]).await;
    assert_eq!(
        through(&format!("socks5h://127.0.0.1:{port}")).await,
        NetError::ProxyUnavailable
    );
}

/// A server on loopback speaking HTTP/2 (prior knowledge) that answers the first request's headers
/// with `answer(stream id)`.
async fn http2_server(answer: impl Fn(u32) -> Vec<u8> + Send + 'static) -> u16 {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut preface = [0u8; 24];
        stream.read_exact(&mut preface).await.unwrap();
        // Its own SETTINGS, empty.
        stream
            .write_all(&[0, 0, 0, 4, 0, 0, 0, 0, 0])
            .await
            .unwrap();
        loop {
            let mut head = [0u8; 9];
            if stream.read_exact(&mut head).await.is_err() {
                return;
            }
            let len = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
            let id = u32::from_be_bytes([head[5], head[6], head[7], head[8]]) & 0x7fff_ffff;
            let mut payload = vec![0u8; len];
            if stream.read_exact(&mut payload).await.is_err() {
                return;
            }
            let reply = match (head[3], head[4] & 1) {
                // The client's SETTINGS, acknowledged.
                (4, 0) => vec![0, 0, 0, 4, 1, 0, 0, 0, 0],
                // HEADERS.
                (1, _) => answer(id),
                _ => continue,
            };
            if stream.write_all(&reply).await.is_err() {
                return;
            }
        }
    });
    port
}

/// What the adaptor makes of a request to the server on `port`.
async fn over_http2(port: u16) -> NetError {
    let client = wreq::Client::builder().http2_only().build().unwrap();
    let err = client
        .post(format!("http://127.0.0.1:{port}/gateway/graphql"))
        .body("{}")
        .send()
        .await
        .unwrap_err();
    match to_scrape_error(err) {
        ScrapeError::Network { kind, message, .. } => {
            println!("{message}");
            kind
        }
        other => panic!("{other:?}"),
    }
}

/// A frame of `kind` on stream `id` carrying `payload`.
fn frame(kind: u8, id: u32, payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() as u32).to_be_bytes();
    let mut frame = vec![len[1], len[2], len[3], kind, 0];
    frame.extend_from_slice(&id.to_be_bytes());
    frame.extend_from_slice(payload);
    frame
}

/// A stream the site reset (`RST_STREAM`, whatever its reason) is a reset: only the site can send
/// one.
#[tokio::test]
async fn a_stream_the_site_reset_is_a_reset() {
    // PROTOCOL_ERROR, INTERNAL_ERROR, CANCEL.
    for code in [0x1u32, 0x2, 0x8] {
        let port = http2_server(move |id| frame(3, id, &code.to_be_bytes())).await;
        assert_eq!(over_http2(port).await, NetError::Reset, "reset with {code}");
    }
    // DATA on stream 0, which no stream is: the connection's error.
    let port = http2_server(|_| frame(0, 0, b"x")).await;
    assert_eq!(over_http2(port).await, NetError::Protocol);
}
