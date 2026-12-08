use std::time::Duration;

use super::*;

/// A value kept, owning `.0` bytes.
#[derive(Debug, PartialEq, Eq)]
struct Value(usize);

impl Weigh for Value {
    fn heap(&self) -> usize {
        self.0
    }
}

/// Room enough for every value these tests keep.
const ROOM: u64 = 1 << 20;

/// A warm state on `origin`, out directly.
fn key(origin: &str) -> WarmKey {
    WarmKey {
        origin: origin.into(),
        exit: None,
    }
}

/// A rotating seed's exit through the site token `token`.
fn rotating(token: &str, exit_ip: Option<&str>) -> ProxyRef {
    ProxyRef {
        id: "rot".into(),
        kind: nr_shared::model::ProxyKind::Rotating,
        sticky_ms: Some(600_000),
        url: Some(format!("http://u-{token}:pw@gw:7000")),
        market: None,
        place: None,
        group: None,
        exit_ip: exit_ip.map(str::to_string),
        token: Some(nr_shared::model::SiteToken {
            token: token.into(),
            given_at_ms: 1,
        }),
    }
}

/// The warm state on `https://a.com` through `proxy`.
fn through(proxy: ProxyRef) -> WarmKey {
    WarmKey {
        exit: Some(proxy),
        ..key("https://a.com")
    }
}

/// The origins listed, as the registry is told.
fn origins(kept: &Kept<Value>) -> Vec<String> {
    kept.keys().into_iter().map(|k| k.origin).collect()
}

/// Whether a change was told since it was last heard.
async fn told(changes: &Changes) -> bool {
    tokio::time::timeout(Duration::ZERO, changes.heard())
        .await
        .is_ok()
}

/// What a warm state is kept with whose connections stay open.
fn open() -> BoxFuture<'static, ()> {
    futures::future::pending().boxed()
}

/// What a warm state is kept with whose connections the returned sender closes.
fn closing() -> (tokio::sync::oneshot::Sender<()>, BoxFuture<'static, ()>) {
    let (close, closed) = tokio::sync::oneshot::channel::<()>();
    let closed = async move {
        let _ = closed.await;
    };
    (close, closed.boxed())
}

/// Whether a change is told with no time passing, at most a second of the paused clock later.
async fn told_at_once(changes: &Changes) -> bool {
    let at = tokio::time::Instant::now();
    let heard = tokio::time::timeout(Duration::from_secs(1), changes.heard()).await;
    heard.is_ok() && tokio::time::Instant::now() == at
}

/// A warm state lasts while one of the connections it was kept with is open: once the proxy or the
/// site closed the last, it is withdrawn, told by the close itself, with no time passing.
#[tokio::test(start_paused = true)]
async fn a_warm_state_is_withdrawn_once_its_connections_closed() {
    let kept = Kept::new(ROOM);
    let changes = kept.changes();
    let (close, closed) = closing();
    kept.keep_warm(key("https://a.com"), Value(1), closed);
    kept.keep_warm(key("https://b.com"), Value(1), open());
    assert!(told(&changes).await);
    assert_eq!(origins(&kept).len(), 2);

    close.send(()).unwrap();
    assert!(told_at_once(&changes).await, "a state withdrawn is a change");
    assert_eq!(origins(&kept), vec!["https://b.com".to_string()]);
    assert_eq!(kept.take_warm("https://a.com", None), None, "nor taken");
    let b = u64::from(weight(&key("https://b.com"), &Value(1)));
    assert_eq!(kept.state().bytes, b, "nor counted");
}

/// A close is the state's it was kept with: one taken by a step and kept again is watched anew, and
/// a state none of whose connections is open is never kept.
#[tokio::test(start_paused = true)]
async fn a_close_withdraws_only_the_state_it_was_kept_with() {
    let kept = Kept::new(ROOM);
    let changes = kept.changes();
    let (first_close, first) = closing();
    kept.keep_warm(key("https://a.com"), Value(1), first);
    let taken = kept.take_warm("https://a.com", None).unwrap();
    kept.keep_warm(key("https://a.com"), taken, open());
    told(&changes).await;
    // The first watch stopped with the entry it was kept with.
    let _ = first_close.send(());
    assert!(!told_at_once(&changes).await, "kept again, it stays");
    assert_eq!(origins(&kept), vec!["https://a.com".to_string()]);

    let closed: BoxFuture<'static, ()> = futures::future::ready(()).boxed();
    kept.keep_warm(key("https://c.com"), Value(1), closed);
    assert!(!told(&changes).await, "none open: not listed");
    assert_eq!(kept.take_warm("https://c.com", None), None);
}

#[tokio::test(start_paused = true)]
async fn a_warm_state_is_listed_until_taken_and_taken_once() {
    let kept = Kept::new(ROOM);
    let changes = kept.changes();
    kept.keep_warm(key("https://a.com"), Value(1), open());
    assert!(told(&changes).await, "a state listed anew is a change");
    assert_eq!(origins(&kept), vec!["https://a.com".to_string()]);
    assert_eq!(kept.take_warm("https://a.com", None), Some(Value(1)));
    assert!(told(&changes).await, "a state taken is a change");
    assert!(kept.keys().is_empty(), "not listed while a step uses it");
    assert_eq!(kept.take_warm("https://a.com", None), None, "taken once");
    assert_eq!(kept.state().bytes, 0, "nor counted");
}

/// A state is its origin through its exit.
#[tokio::test(start_paused = true)]
async fn each_exit_keeps_a_warm_state_of_its_own() {
    let kept = Kept::new(ROOM);
    let changes = kept.changes();
    kept.keep_warm(through(rotating("t1", None)), Value(1), open());
    told(&changes).await;
    assert_eq!(kept.take_warm("https://a.com", Some(&rotating("t2", None))), None);
    assert_eq!(kept.take_warm("https://a.com", None), None);
    kept.keep_warm(
        through(rotating("t1", Some("203.0.113.9"))),
        Value(2),
        open(),
    );
    assert!(told(&changes).await, "listed as it went out this time");
    let listed = kept.keys();
    assert_eq!(listed.len(), 1, "in place of what was kept for it");
    assert_eq!(
        listed[0].exit.as_ref().and_then(|e| e.exit_ip.as_deref()),
        Some("203.0.113.9")
    );
    assert_eq!(
        kept.take_warm("https://a.com", Some(&rotating("t1", None))),
        Some(Value(2))
    );
}

/// A session's value is taken by its key alone and never listed as a warm state.
#[tokio::test(start_paused = true)]
async fn a_sessions_value_is_its_own() {
    let kept = Kept::new(ROOM);
    let changes = kept.changes();
    kept.keep_session("s1".into(), Value(1));
    assert!(kept.keys().is_empty());
    assert!(!told(&changes).await, "no warm state listed changed");
    assert_eq!(kept.take_warm("https://a.com", None), None);
    assert_eq!(kept.take_session("s2"), None);
    assert_eq!(kept.take_session("s1"), Some(Value(1)));
    assert_eq!(kept.state().bytes, 0);
}

#[tokio::test(start_paused = true)]
async fn bounded_by_bytes_the_one_kept_longest_ago_dropped_first() {
    let one = u64::from(weight(&key("https://a.com"), &Value(1000)));
    let kept = Kept::new(2 * one);
    let changes = kept.changes();
    for origin in ["https://a.com", "https://b.com"] {
        kept.keep_warm(key(origin), Value(1000), open());
    }
    // Used again, `a` was kept last.
    let a = kept.take_warm("https://a.com", None).unwrap();
    kept.keep_warm(key("https://a.com"), a, open());
    told(&changes).await;
    kept.keep_warm(key("https://c.com"), Value(1000), open());
    assert!(told(&changes).await, "a state dropped is a change");
    assert_eq!(
        origins(&kept),
        vec!["https://a.com".to_string(), "https://c.com".to_string()]
    );
    assert_eq!(kept.state().bytes, 2 * one);
    // One that does not fit alone is not kept.
    kept.keep_session("s1".into(), Value(usize::try_from(3 * one).unwrap()));
    assert_eq!(kept.take_session("s1"), None);
}

/// A state kept again through the same exit, which now weighs more (an exit address it was not
/// known by), is counted as it weighs now: taken, it leaves nothing counted.
#[tokio::test(start_paused = true)]
async fn a_state_kept_again_is_counted_as_it_weighs_now() {
    let kept = Kept::new(ROOM);
    kept.keep_warm(through(rotating("t1", None)), Value(1), open());
    let heavier = through(rotating("t1", Some("203.0.113.7")));
    let weighs = u64::from(weight(&heavier, &Value(5)));
    kept.keep_warm(heavier, Value(5), open());
    assert_eq!(kept.state().bytes, weighs, "the value it holds now");
    assert_eq!(
        kept.take_warm("https://a.com", Some(&rotating("t1", None))),
        Some(Value(5))
    );
    assert_eq!(kept.state().bytes, 0, "and what it weighed");
}
