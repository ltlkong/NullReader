use std::collections::{HashMap, HashSet};

use crate::model::{GroupKey, ProxyKind, ProxySeed, SiteToken};
use crate::proxy_pool::{MemoryProxyStore, ProxyState, ProxyStore};
use crate::time::Clock;

use super::*;

const SITE: &str = "https://a.example";
const WINDOW: u64 = 600_000;
const LIMITS: Limits = Limits {
    site: 2,
    running: 8,
};

fn store(now: u64) -> MemoryProxyStore {
    MemoryProxyStore::new(Clock::simulated(now))
}

/// Seed `seed`'s take of a token on `origin` for a use needed until `needs`, avoiding `avoid`.
fn take<'a>(origin: &'a str, seed: &'a str, needs: u64, avoid: &'a [ExitAddress]) -> TokenTake<'a> {
    TokenTake {
        origin,
        seed,
        window_ms: WINDOW,
        needs_until_ms: needs,
        limits: LIMITS,
        avoid,
    }
}

fn address(seed: &str, token: &SiteToken) -> ExitAddress {
    ExitAddress::through(seed, &token.token)
}

fn drop_of(seed: &str, token: &SiteToken) -> TokenDrop {
    TokenDrop {
        origin: SITE.into(),
        address: address(seed, token),
    }
}

/// One use of the seed `rot`'s address through `token` against the site at `now`.
async fn use_once(store: &MemoryProxyStore, token: &SiteToken, now: u64) {
    store
        .record_use(
            &address("rot", token),
            &GroupKey::of("rot", None),
            SITE,
            now,
        )
        .await
        .unwrap();
}

#[test]
fn a_token_is_made_unique_and_alphanumeric() {
    let (a, b) = (fresh_token(), fresh_token());
    assert_ne!(a, b);
    for token in [a, b] {
        assert_eq!(token.len(), 16);
        assert!(token.chars().all(|c| c.is_ascii_alphanumeric()), "{token}");
    }
}

/// A calm site sees one address from the seed: every use under both limits takes the token given
/// first; each seed and each site has its own.
#[tokio::test]
async fn a_calm_site_takes_the_token_given_first() {
    let now = 1_000_000;
    let store = store(now);
    let first = store
        .take_token(&take(SITE, "rot", now + 30_000, &[]), now)
        .await
        .unwrap();
    assert_eq!(first.given_at_ms, now);
    let again = store
        .take_token(&take(SITE, "rot", now + 90_000, &[]), now + 60_000)
        .await
        .unwrap();
    assert_eq!(again, first, "a use within its window and limits takes it");
    let other_seed = store
        .take_token(&take(SITE, "rot-2", now + 30_000, &[]), now)
        .await
        .unwrap();
    assert_ne!(other_seed.token, first.token, "each seed its own");
    let other_site = store
        .take_token(&take("https://b.example", "rot", now + 30_000, &[]), now)
        .await
        .unwrap();
    assert_ne!(other_site.token, first.token, "each site its own");
}

/// The two limits count each token as an address of its own: a token at the site's limit in the
/// usage window, or with as many steps running through it as the running limit, is passed over,
/// and when every token of the site is at either, the site is given one more. Under them again,
/// the one given first is taken again.
#[tokio::test]
async fn a_busy_site_is_given_one_more_token_when_its_tokens_are_at_a_limit() {
    let now = 1_000_000;
    let store = store(now);
    let first = store
        .take_token(&take(SITE, "rot", now + 30_000, &[]), now)
        .await
        .unwrap();
    use_once(&store, &first, now).await;
    use_once(&store, &first, now).await;
    // Later in the same usage window.
    let at = now + 10;
    let second = store
        .take_token(&take(SITE, "rot", at + 30_000, &[]), at)
        .await
        .unwrap();
    assert_ne!(
        second.token, first.token,
        "the first is at the site's limit"
    );
    assert_eq!(second.given_at_ms, at);
    use_once(&store, &second, at).await;
    assert_eq!(
        store
            .take_token(&take(SITE, "rot", at + 30_000, &[]), at)
            .await
            .unwrap(),
        second,
        "the second is under it"
    );

    // The next usage window: both under the site's limit, the first given first.
    let next = now + 1_000;
    assert_eq!(
        store
            .take_token(&take(SITE, "rot", next + 30_000, &[]), next)
            .await
            .unwrap(),
        first
    );

    // Eight steps running through the first: at the running limit.
    let running = (0..8)
        .map(|i| (format!("item-{i}"), next + 60_000))
        .collect();
    store.set_running(HashMap::from([(
        address("rot", &first).to_string(),
        running,
    )]));
    assert_eq!(
        store
            .take_token(&take(SITE, "rot", next + 30_000, &[]), next)
            .await
            .unwrap(),
        second,
        "the first has as many steps running through it as the limit"
    );
    assert_eq!(store.site_tokens(SITE).await.unwrap().0.len(), 2);
}

/// A use told to avoid some addresses (an earn: those the site's other sessions carry) takes a
/// token none of them is, a new one when each of the site's is.
#[tokio::test]
async fn a_take_avoids_the_addresses_it_is_told_to() {
    let now = 1_000_000;
    let store = store(now);
    let first = store
        .take_token(&take(SITE, "rot", now + 30_000, &[]), now)
        .await
        .unwrap();
    let used = [address("rot", &first)];
    let at = now + 10;
    let other = store
        .take_token(&take(SITE, "rot", at + 30_000, &used), at)
        .await
        .unwrap();
    assert_ne!(other.token, first.token);
    assert_eq!(
        store
            .take_token(&take(SITE, "rot", at + 30_000, &used), at)
            .await
            .unwrap(),
        other,
        "the one none of them is"
    );
    assert_eq!(
        store
            .take_token(&take(SITE, "rot", at + 30_000, &[]), at)
            .await
            .unwrap(),
        first,
        "a use told to avoid none takes the one given first"
    );
}

/// A token whose window, from its giving, would end before the use needs it is not taken: the use
/// is given a new one, and the old one stays for the uses it lasts.
#[tokio::test]
async fn a_token_that_would_end_before_the_use_is_passed_over() {
    let now = 1_000_000;
    let store = store(now);
    let first = store
        .take_token(&take(SITE, "rot", now + 30_000, &[]), now)
        .await
        .unwrap();
    let at = now + 300_000;
    let longer = store
        .take_token(&take(SITE, "rot", now + WINDOW, &[]), at)
        .await
        .unwrap();
    assert_ne!(longer.token, first.token);
    assert_eq!(longer.given_at_ms, at, "its window runs from its giving");
    assert_eq!(
        store
            .take_token(&take(SITE, "rot", at + 30_000, &[]), at)
            .await
            .unwrap(),
        first,
        "a shorter use takes the one given first"
    );
    assert_eq!(
        store.site_tokens(SITE).await.unwrap().0,
        HashSet::from([address("rot", &first), address("rot", &longer)])
    );
}

/// A token is dropped alone: the site's other tokens stay, and the next use takes one of them.
#[tokio::test]
async fn a_token_is_dropped_alone() {
    let now = 1_000_000;
    let store = store(now);
    let first = store
        .take_token(&take(SITE, "rot", now + 30_000, &[]), now)
        .await
        .unwrap();
    let used = [address("rot", &first)];
    let second = store
        .take_token(&take(SITE, "rot", now + 30_000, &used), now)
        .await
        .unwrap();
    assert!(store.drop_token(&drop_of("rot", &first)).await.unwrap());
    assert!(
        !store.drop_token(&drop_of("rot", &first)).await.unwrap(),
        "it is the site's no longer"
    );
    assert_eq!(
        store.site_tokens(SITE).await.unwrap().0,
        HashSet::from([address("rot", &second)])
    );
    assert_eq!(
        store
            .take_token(&take(SITE, "rot", now + 30_000, &[]), now)
            .await
            .unwrap(),
        second,
        "the next use takes the site's other token"
    );
}

/// A token whose window ended is the site's no longer.
#[tokio::test(start_paused = true)]
async fn a_token_ends_with_its_window() {
    let now = 1_000_000;
    let store = store(now);
    store
        .take_token(&take(SITE, "rot", now + 30_000, &[]), now)
        .await
        .unwrap();
    assert_eq!(store.site_tokens(SITE).await.unwrap().0.len(), 1);
    tokio::time::advance(std::time::Duration::from_millis(WINDOW)).await;
    assert!(store.site_tokens(SITE).await.unwrap().0.is_empty());
}

#[test]
fn an_exit_shows_the_site_its_address_while_its_token_is_among_the_sites() {
    let rot = ProxyState::new(ProxySeed {
        id: "rot".into(),
        kind: ProxyKind::Rotating,
        url: Some("http://u-{session}:p@gw:1".into()),
        market: None,
        sticky_ms: Some(WINDOW),
        group: None,
    });
    let isp = ProxyState::new(ProxySeed {
        id: "isp".into(),
        kind: ProxyKind::Isp,
        url: Some("http://isp:1".into()),
        market: None,
        sticky_ms: None,
        group: None,
    });
    let token = |t: &str| SiteToken {
        token: t.into(),
        given_at_ms: 0,
    };
    let tokens = SiteTokens(HashSet::from([
        ExitAddress::through("rot", "a1"),
        ExitAddress::through("rot", "c3"),
    ]));
    assert!(tokens.shows(&rot.exit(Some(token("a1")))));
    assert!(tokens.shows(&rot.exit(Some(token("c3")))));
    assert!(!tokens.shows(&rot.exit(Some(token("b2")))), "dropped");
    assert!(
        !SiteTokens::default().shows(&rot.exit(Some(token("a1")))),
        "ended"
    );
    assert!(tokens.shows(&isp.exit(None)), "any other seed always");
}
