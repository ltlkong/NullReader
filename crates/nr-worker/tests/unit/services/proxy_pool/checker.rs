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
            country: Some("CA".into()),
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
    assert_eq!(place.country.as_deref(), Some("DE"));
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
    let why = probe(&seed, "http://127.0.0.1:9/json").await.unwrap_err();
    assert!(
        why.starts_with("the seed's url is not a proxy url: "),
        "{why}"
    );
}
