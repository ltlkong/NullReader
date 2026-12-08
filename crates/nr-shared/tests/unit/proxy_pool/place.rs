use super::*;
use crate::model::{ExitPlace, GeoPoint};

fn exit(kind: ProxyKind, market: Option<&str>, place: Option<ExitPlace>) -> ProxyRef {
    ProxyRef {
        id: "seed".into(),
        kind,
        sticky_ms: (kind == ProxyKind::Rotating).then_some(600_000),
        url: Some("http://seed:1".into()),
        market: market.map(|m| Country::parse(m).unwrap()),
        place,
        group: None,
        exit_ip: None,
        token: None,
    }
}

fn whole(country: &str) -> ExitPlace {
    ExitPlace {
        country: Some(Country::parse(country).unwrap()),
        timezone: Some("Europe/Berlin".into()),
        location: Some(GeoPoint {
            latitude: 52.5,
            longitude: 13.4,
        }),
    }
}

#[test]
fn a_place_known_whole_is_shown() {
    let shown = exit(ProxyKind::Isp, None, Some(whole("DE")))
        .shown_place(true)
        .unwrap()
        .expect("shown");
    assert_eq!(shown.timezone, "Europe/Berlin");
    assert_eq!(shown.location.latitude, 52.5);
}

/// A rotating seed's check measured one of its exits.
#[test]
fn a_rotating_exit_out_of_its_market_shows_no_place() {
    let out = exit(ProxyKind::Rotating, Some("US"), Some(whole("DE")));
    assert_eq!(out.shown_place(true), Ok(None));
    let within = exit(ProxyKind::Rotating, Some("de"), Some(whole("DE")));
    assert!(within.shown_place(true).unwrap().is_some());
}

/// A place not known whole is the step's failure only where it is required.
#[test]
fn a_place_not_known_fails_only_where_it_is_required() {
    let partial = ExitPlace {
        country: Some(Country::from_static("DE")),
        timezone: None,
        location: None,
    };
    let seed = exit(ProxyKind::Isp, None, Some(partial));
    assert_eq!(seed.shown_place(false), Ok(None));
    assert_eq!(
        seed.shown_place(true),
        Err(PlaceUnknown::Missing {
            seed: "seed".into(),
            missing: "time zone, no position".into(),
        })
    );
    assert_eq!(shown_place(None, false), Ok(None));
    assert_eq!(shown_place(None, true), Err(PlaceUnknown::NoSeed));
}

/// The seed's state shows what the step's exit made of it shows.
#[test]
fn a_seed_and_its_exit_show_the_same_place() {
    let mut state = ProxyState::new(crate::model::ProxySeed {
        id: "seed".into(),
        kind: ProxyKind::Isp,
        url: Some("http://seed:1".into()),
        market: None,
        sticky_ms: None,
        group: None,
    });
    state.exit_place = Some(whole("DE"));
    assert_eq!(state.shown_place(true), state.exit(None).shown_place(true));
}
