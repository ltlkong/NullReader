use crate::model::{ProxyKind, ProxySeed, SiteToken};
use crate::proxy_pool::ProxyState;

use super::*;

fn seed(id: &str, kind: ProxyKind, sticky_ms: Option<u64>) -> ProxySeed {
    ProxySeed {
        id: id.into(),
        kind,
        url: Some("http://u-{session}:p@gw:1".into()),
        market: None,
        sticky_ms,
        group: None,
    }
}

/// An `isp` or `local` seed has one address, its own, on every site; a rotating seed none of its
/// own, only those of its site tokens.
#[test]
fn a_seed_has_its_own_address_unless_it_rotates() {
    let isp = seed("isp-1", ProxyKind::Isp, None);
    let own = ExitAddress::own(&isp).unwrap();
    assert_eq!((own.seed(), own.token()), ("isp-1", None));
    assert_eq!(
        ExitAddress::own(&seed("rot", ProxyKind::Rotating, Some(600_000))),
        None
    );
}

/// An exit goes out through its seed's own address, or a rotating seed's through the token it
/// carries.
#[test]
fn an_exit_goes_out_through_its_seeds_address_or_its_token() {
    let token = SiteToken {
        token: "a1".into(),
        given_at_ms: 0,
    };
    let rot = ProxyState::new(seed("rot", ProxyKind::Rotating, Some(600_000)));
    assert_eq!(
        ExitAddress::of(&rot.exit(Some(token))),
        ExitAddress::through("rot", "a1")
    );
    let isp = seed("isp-1", ProxyKind::Isp, None);
    assert_eq!(
        ExitAddress::of(&ProxyState::new(isp.clone()).exit(None)),
        ExitAddress::own(&isp).unwrap()
    );
}

/// An address is keyed as the store keys it and read back from its key the same.
#[test]
fn an_address_is_read_back_from_its_key() {
    let through = ExitAddress::through("rot", "a1");
    assert_eq!(through.to_string(), "rot/a1");
    assert_eq!(ExitAddress::from_key("rot/a1"), through);
    let own = ExitAddress::own(&seed("isp-1", ProxyKind::Isp, None)).unwrap();
    assert_eq!(own.to_string(), "isp-1");
    assert_eq!(ExitAddress::from_key("isp-1"), own);
}
