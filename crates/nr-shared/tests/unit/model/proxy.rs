use super::*;
use crate::proxy_pool::ProxyState;

#[test]
fn seed_ids() {
    for ok in ["local", "res-us.1", "isp_de", "a..b", "check"] {
        assert!(is_valid_seed_id(ok), "{ok}");
    }
    for bad in ["", ".", "..", "a/b", "a b", "x?y", &"a".repeat(129)] {
        assert!(!is_valid_seed_id(bad), "{bad}");
    }
}

#[test]
fn rotating_seed_substitutes_session() {
    let seed = ProxySeed {
        id: "res-us".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://user-session-{session}:pw@gw.example:7000".into()),
        market: Some(Country::from_static("US")),
        sticky_ms: Some(600_000),
        group: None,
    };
    assert!(seed.validate().is_ok());
    assert_eq!(
        ProxyState::new(seed.clone())
            .exit(Some(SiteToken {
                token: "ab12".into(),
                given_at_ms: 0
            }))
            .url
            .as_deref(),
        Some("http://user-session-ab12:pw@gw.example:7000")
    );
}

#[test]
fn local_seed_is_direct_and_validation_matches_kind() {
    let local = ProxySeed::local();
    assert!(local.validate().is_ok());
    assert_eq!(
        ProxyState::new(local.clone()).exit(None),
        ProxyRef {
            id: "local".into(),
            kind: ProxyKind::Local,
            sticky_ms: None,
            url: None,
            market: None,
            place: None,
            group: None,
            exit_ip: None,
            token: None,
        }
    );
    let bad = ProxySeed {
        kind: ProxyKind::Rotating,
        url: Some("http://gw:1".into()),
        id: "r".into(),
        market: None,
        sticky_ms: None,
        group: None,
    };
    assert!(bad.validate().is_err());
    let bad = ProxySeed {
        kind: ProxyKind::Isp,
        url: None,
        id: "i".into(),
        market: None,
        sticky_ms: None,
        group: None,
    };
    assert!(bad.validate().is_err());
}

#[test]
fn a_url_is_one_a_connection_can_be_made_through() {
    let seed = |kind, url: &str| ProxySeed {
        id: "p".into(),
        kind,
        url: Some(url.into()),
        market: None,
        sticky_ms: None,
        group: None,
    };
    // A rotating seed's url as it is with a session token in its place.
    let rotating = ProxySeed {
        sticky_ms: Some(600_000),
        ..seed(ProxyKind::Rotating, "socks5h://u-{session}:pw@gw:1")
    };
    assert_eq!(rotating.validate(), Ok(()));
    for bad in ["http://u:pw@bad host:1", "not a url"] {
        assert_eq!(
            seed(ProxyKind::Isp, bad).validate(),
            Err("url is not a valid proxy url".into()),
            "{bad}"
        );
    }
}

#[test]
fn a_rotating_seed_says_how_long_a_session_keeps_its_exit() {
    let rotating = |sticky_ms| ProxySeed {
        id: "r".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://u-{session}:pw@gw:1".into()),
        market: None,
        sticky_ms,
        group: None,
    };
    let refused = Err(
        "a rotating seed needs sticky_ms, a second (1000) or more: how long a session keeps its exit"
            .to_string(),
    );
    assert_eq!(rotating(None).validate(), refused);
    assert_eq!(rotating(Some(0)).validate(), refused);
    assert_eq!(rotating(Some(999)).validate(), refused);
    assert_eq!(rotating(Some(1_000)).validate(), Ok(()));
}

#[test]
fn the_country_an_exit_comes_out_in_is_the_measured_one_alone() {
    let exit = ProxySeed {
        id: "r".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://u-{session}:pw@gw:1".into()),
        market: Some(Country::from_static("US")),
        sticky_ms: Some(600_000),
        group: None,
    };
    let mut exit = ProxyState::new(exit).exit(Some(SiteToken {
        token: "t".into(),
        given_at_ms: 0,
    }));
    assert_eq!(exit.country(), None, "not checked yet: none");
    exit.place = Some(ExitPlace {
        country: Some(Country::from_static("DE")),
        timezone: None,
        location: None,
    });
    assert_eq!(
        exit.country(),
        Some(Country::from_static("DE")),
        "its market is not its country"
    );
}

#[test]
fn groups_are_optional_named_and_kept_apart_from_seed_ids() {
    let mut seed = ProxySeed {
        id: "isp-1".into(),
        kind: ProxyKind::Isp,
        url: Some("http://isp:1".into()),
        market: None,
        sticky_ms: None,
        group: None,
    };
    assert_eq!(seed.group_key().as_str(), "s:isp-1", "a group of its own");
    seed.group = Some("isp-1".into());
    assert_eq!(
        seed.group_key().as_str(),
        "g:isp-1",
        "not the seed's own group"
    );
    assert!(seed.validate().is_ok());
    for bad in ["", "a b", "a/b", "a:b"] {
        seed.group = Some(bad.into());
        assert!(seed.validate().is_err(), "{bad}");
    }
    let without: ProxySeed = serde_json::from_str(
        r#"{"id":"a","kind":"isp","url":"http://a:1","market":null,"sticky_ms":null}"#,
    )
    .unwrap();
    assert_eq!(without.group, None, "stored before groups existed");
}
