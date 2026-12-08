//! Drift check: what this adaptor puts on the wire for the built-in identity must match captures of
//! real Chrome 158 on Linux.

use std::collections::BTreeMap;

use nr_scraper::interfaces::bundle::{
    BrowserIdentity, Cookie, SessionBundle, SessionCapture, SessionState,
};
use nr_testing::light::IDENTITY;

use crate::wreq::fetch::transport::{self, Transports};
use crate::wreq::fetch::wire::{Seen, answering_ok, client, ctx, light_request, url};

const FRESH: [&str; 2] = [
    include_str!("../../../../fixtures/wreq/drift/chrome-158-linux/fresh-1.json"),
    include_str!("../../../../fixtures/wreq/drift/chrome-158-linux/fresh-2.json"),
];
/// A capture with a cookie set for the site.
const COOKIE: &str = include_str!("../../../../fixtures/wreq/drift/chrome-158-linux/cookie.json");

#[test]
fn the_built_in_identity_is_the_browsers() {
    let identity = IDENTITY.clone();
    let fresh: Vec<Seen> = FRESH.iter().map(|f| Seen::of_fixture(f)).collect();
    // Two fresh browsers showed the same: it is not one connection's luck.
    assert_eq!(fresh[0], fresh[1]);
    assert_eq!(identity.transport, fresh[0].transport);
    let with_cookie = Seen::of_fixture(COOKIE);
    let recorded: Vec<(String, String)> = identity
        .headers
        .iter()
        .filter(|(n, _)| n != "cookie")
        .cloned()
        .collect();
    assert_eq!(recorded, fresh[0].headers);
    let names = |h: &[(String, String)]| h.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(names(&identity.headers), names(&with_cookie.headers));
}

#[tokio::test]
async fn the_wire_is_the_browsers() {
    let mut endpoint = answering_ok().await;
    let ctx = ctx(&url(&endpoint), None);
    let seen = Seen::of(&light_request(&mut endpoint, &ctx).await);
    let browser = Seen::of_fixture(FRESH[0]);
    assert_eq!(
        seen, browser,
        "the adaptor's wire drifted from Chrome 158's:\n{seen:#?}"
    );
}

#[tokio::test]
async fn cookies_go_where_the_browser_puts_them() {
    let mut endpoint = answering_ok().await;
    let state = SessionState {
        cookies: vec![Cookie {
            name: "nrprobe".into(),
            value: "1".into(),
            domain: "localhost".into(),
            host_only: true,
            path: "/".into(),
            expires: None,
            secure: true,
            http_only: false,
            same_site: None,
        }],
        ..SessionState::default()
    };
    let capture = SessionCapture {
        identity: (**IDENTITY).clone(),
        asked_hints: BTreeMap::default(),
        state,
    };
    let session = SessionBundle::new(&url(&endpoint), 0, capture);
    let ctx = ctx(&url(&endpoint), Some(session));
    let seen = Seen::of(&light_request(&mut endpoint, &ctx).await);
    assert_eq!(seen.headers, Seen::of_fixture(COOKIE).headers);
}

/// A session captured by a browser whose recorded headers differ from the built-in identity's.
#[tokio::test]
async fn a_session_is_presented_with_its_browsers_own_headers() {
    let mut captured: BrowserIdentity = (**IDENTITY).clone();
    for (name, value) in &mut captured.headers {
        match name.as_str() {
            "user-agent" => *value = value.replace("Chrome/158.0.0.0", "Chrome/158.0.0.1"),
            "accept-language" => *value = "de-DE,de;q=0.9".into(),
            _ => {}
        }
    }
    let mut endpoint = answering_ok().await;
    let capture = SessionCapture {
        identity: captured.clone(),
        asked_hints: BTreeMap::default(),
        state: SessionState::default(),
    };
    let session = SessionBundle::new(&url(&endpoint), 0, capture);
    let ctx = ctx(&url(&endpoint), Some(session));
    let seen = Seen::of(&light_request(&mut endpoint, &ctx).await);
    let recorded: Vec<(String, String)> = captured
        .headers
        .iter()
        .filter(|(n, _)| n != "cookie")
        .cloned()
        .collect();
    assert_eq!(seen.headers, recorded);
    let value = |name: &str| {
        seen.headers
            .iter()
            .find(|(n, _)| n == name)
            .unwrap()
            .1
            .clone()
    };
    assert!(value("user-agent").contains("Chrome/158.0.0.1"));
    assert_eq!(value("accept-language"), "de-DE,de;q=0.9");
    assert_eq!(seen.transport, captured.transport);
}

#[tokio::test]
async fn every_listed_transport_is_what_the_wire_shows() {
    let identity = IDENTITY.clone();
    for (profile, tls, wire) in Transports::get().entries() {
        let mut endpoint = answering_ok().await;
        let mut emulation =
            transport::emulation(profile, identity.transport.http2.headers_priority);
        emulation.headers.clear();
        // A visitor's client, as the adaptor builds it.
        let client = (client().build)().build().unwrap();
        let request = client
            .get(url(&endpoint))
            .emulation(emulation)
            .send();
        let (resp, captured) = tokio::join!(request, endpoint.next());
        resp.unwrap();
        let seen = Seen::of(&captured.unwrap());
        assert_eq!(
            (&seen.transport.tls, &seen.transport.http2.settings),
            (tls, &wire.settings),
            "{profile:?}"
        );
        assert_eq!(
            (
                seen.transport.http2.window_update,
                &seen.transport.http2.pseudo_header_order
            ),
            (wire.window_update, &wire.pseudo_header_order),
            "{profile:?}"
        );
    }
}
