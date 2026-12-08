use super::*;
use crate::model::{ProxyKind, ProxySeed};
use crate::proxy_pool::{ProxyState, SeedUsage, SiteMarks};

/// A rotating seed's exit through the site's token `token`, given at `given_at_ms`.
fn rotating(token: &str, given_at_ms: u64) -> ProxyRef {
    ProxyRef {
        id: "rot".into(),
        kind: ProxyKind::Rotating,
        sticky_ms: Some(600_000),
        url: Some(format!("http://u-{token}:pw@gw:7000")),
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: Some(SiteToken {
            token: token.into(),
            given_at_ms,
        }),
    }
}

/// The healthy seed `id` of `kind`, with no mark on the site.
fn candidate(id: &str, kind: ProxyKind) -> ProxyCandidate {
    let mut state = ProxyState::new(ProxySeed {
        id: id.into(),
        kind,
        url: (kind != ProxyKind::Local).then(|| "http://u-{session}:pw@gw:7000".into()),
        market: None,
        sticky_ms: (kind == ProxyKind::Rotating).then_some(600_000),
        group: None,
    });
    state.healthy = true;
    ProxyCandidate {
        state,
        usage: SeedUsage::default(),
        marks: SiteMarks::default(),
        pace: 1.0,
    }
}

/// A kept exit through a rotating seed ends with its site token's window, which runs from the
/// token's giving, not from the step that kept it (routes.md, **A site's token on a rotating
/// seed**).
#[test]
fn a_rotating_exit_stands_for_its_tokens_window_from_its_giving() {
    let b = rotating("tok", 10_000);
    let seeds = [candidate("rot", ProxyKind::Rotating)];
    assert_eq!(b.expires_at_ms(), Some(610_000));
    assert_eq!(b.standing(&seeds, 10_000), Standing::Usable);
    assert_eq!(b.standing(&seeds, 609_999), Standing::Usable);
    assert_eq!(
        b.standing(&seeds, 610_000),
        Standing::Ended,
        "the token's window over: the exit is gone"
    );
    // Kept by a step that ended at 400_000: what is left of the token's window, not a window of
    // its own.
    assert_eq!(b.ttl_ms(400_000, 86_400_000), 210_000);
    assert_eq!(b.ttl_ms(10_000, 60_000), 60_000, "capped");
}

/// A fixed exit stands while its seed can be used on the site.
#[test]
fn a_fixed_exit_stands_while_its_seed_can_be_used() {
    let b = ProxyRef {
        id: "local".into(),
        kind: ProxyKind::Local,
        sticky_ms: None,
        url: None,
        market: None,
        place: None,
        group: None,
        exit_ip: None,
        token: None,
    };
    let mut seeds = vec![candidate("local", ProxyKind::Local)];
    assert_eq!(b.standing(&seeds, u64::MAX / 2), Standing::Usable);
    assert!(matches!(b.standing(&[], 1), Standing::Unusable(_)));
    seeds[0].marks.down = true;
    assert!(matches!(b.standing(&seeds, 1), Standing::Unusable(_)));
    seeds[0].marks.down = false;
    seeds[0].marks.left_out = true;
    assert!(matches!(b.standing(&seeds, 1), Standing::Unusable(_)));
    // Slowed or refused only ranks fresh exits.
    seeds[0].marks = SiteMarks {
        slowed: true,
        refused: true,
        ..SiteMarks::default()
    };
    assert_eq!(b.standing(&seeds, 1), Standing::Usable);
    assert_eq!(b.ttl_ms(0, 3_600_000), 3_600_000);
}
