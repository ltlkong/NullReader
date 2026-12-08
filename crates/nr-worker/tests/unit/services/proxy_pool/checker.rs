use uuid::Uuid;

use super::*;

#[test]
fn reads_ipinfo_answers() {
    // ipinfo.io/json as it answers (documentation addresses).
    let body = br#"{
            "ip": "203.0.113.7", "hostname": "x.example", "city": "Richmond",
            "region": "British Columbia", "country": "CA", "loc": "49.1700,-123.1368",
            "org": "AS64500 Example", "postal": "V6Y", "timezone": "America/Vancouver"
        }"#;
    let read = reading(body).unwrap();
    assert_eq!(read.exit_ip.as_deref(), Some("203.0.113.7"));
    assert_eq!(
        read.place,
        Some(ExitPlace {
            country: Some(Country::from_static("CA")),
            timezone: Some("America/Vancouver".into()),
            location: Some(GeoPoint {
                latitude: 49.17,
                longitude: -123.1368
            }),
        })
    );
    assert!(read.missing.is_empty());
}

#[test]
fn what_an_answer_does_not_say_is_named() {
    let read = reading(br#"{"ip": "203.0.113.8", "country": "de"}"#).unwrap();
    assert_eq!(read.exit_ip.as_deref(), Some("203.0.113.8"));
    let place = read.place.unwrap();
    assert_eq!(place.country.as_ref().map(Country::as_str), Some("DE"));
    assert_eq!((place.timezone, place.location), (None, None));
    assert_eq!(read.missing, ["no time zone", "no position"]);

    let read = reading(br#"{"ip": "203.0.113.9", "loc": "91,0", "timezone": ""}"#).unwrap();
    assert_eq!(read.place, None, "out of range, empty: nothing placed");
    assert_eq!(
        read.missing,
        [
            "no country",
            "no time zone",
            "a position that does not read (\"91,0\": out of range)"
        ]
    );
    let read = reading(br#"{"bogon": true}"#).unwrap();
    assert_eq!((read.exit_ip, read.place), (None, None));
    assert_eq!(
        read.missing,
        ["no ip", "no country", "no time zone", "no position"]
    );
    assert_eq!(
        location(" -33.86 , 151.21 "),
        Ok(GeoPoint {
            latitude: -33.86,
            longitude: 151.21
        })
    );
    assert_eq!(location("49.17"), Err("not \"lat,lon\""));
    assert_eq!(location("49.17,east"), Err("a longitude that is no number"));
}

#[test]
fn an_answer_that_is_not_the_services_fails_the_check_with_why() {
    for body in [&b"not json"[..], b"<html>blocked</html>"] {
        let why = reading(body).unwrap_err();
        assert!(
            why.starts_with("the check service's answer does not read: "),
            "{why}"
        );
    }
}

#[tokio::test]
async fn a_seed_whose_url_is_no_proxy_fails_its_check_with_why() {
    let seed = ProxySeed {
        id: "bad".into(),
        kind: nr_shared::model::ProxyKind::Isp,
        url: Some("http://u:pw@bad host:1".into()),
        market: None,
        sticky_ms: None,
        group: None,
    };
    let why = probe(
        &seed,
        "http://127.0.0.1:9/json",
        "http://127.0.0.1:9/down",
        Uuid::nil(),
    )
    .await
    .unwrap_err();
    assert!(
        why.starts_with("the seed's url is not a proxy url: "),
        "{why}"
    );
}

/// A service of its own: the check's small reply at `/json`, a body of `n` bytes at `/down/{n}`,
/// a failure at `/fail`; its address.
async fn served() -> String {
    use axum::Router;
    use axum::extract::Path;
    use axum::http::StatusCode;
    use axum::routing::get;

    let app = Router::new()
        .route(
            "/json",
            get(|| async {
                r#"{"ip": "203.0.113.7", "country": "CA", "timezone": "America/Vancouver", "loc": "49.17,-123.13"}"#
            }),
        )
        .route(
            "/down/{n}",
            get(|Path(n): Path<usize>| async move { vec![0u8; n] }),
        )
        .route("/fail", get(|| async { StatusCode::SERVICE_UNAVAILABLE }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

/// 2026-12-08: a check downloads a fixed body through the exit, its time the exit's
/// speed; a download that fails is a failed speed check with its reason, never the small reply's
/// time, and leaves the seed's health to the small reply.
#[tokio::test]
async fn a_check_downloads_the_fixed_body_and_says_why_a_download_failed() {
    let base = served().await;
    let local = ProxySeed::local();
    let check = format!("{base}/json");
    let download = |speed: String| {
        let (local, check) = (local.clone(), check.clone());
        async move {
            probe(&local, &check, &speed, Uuid::nil())
                .await
                .expect("the small reply came")
                .download
        }
    };
    assert!(
        download(format!("{base}/down/{SPEED_BYTES}")).await.is_ok(),
        "the fixed body"
    );
    assert_eq!(
        download(format!("{base}/down/1000")).await,
        Err(format!("the download is 1000 bytes, not {SPEED_BYTES}"))
    );
    assert_eq!(
        download(format!("{base}/down/{}", SPEED_BYTES + 1)).await,
        Err(format!("the download is longer than {SPEED_BYTES} bytes"))
    );
    assert_eq!(
        download(format!("{base}/fail")).await,
        Err("the speed service answered 503 Service Unavailable".to_string())
    );
    let why = download("http://127.0.0.1:9/down".into())
        .await
        .unwrap_err();
    assert!(why.starts_with("the download had no answer: "), "{why}");
}
