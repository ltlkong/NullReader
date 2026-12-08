use std::future::ready;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crate::judge::Ended;
use http::{HeaderMap, HeaderValue};
use nr_shared::resources::entry_key;
use nr_testing::resources::MemoryResourceHeadStore;

use super::*;

const URL: &str = "https://a.example/static/app.js";
const BODY: &[u8] = b"console.log(1);";

struct Fixture {
    heads: Arc<MemoryResourceHeadStore>,
    bodies: Arc<MemoryBodies>,
    store: ResourceStore,
    none: HeaderMap,
    /// How many times a request's cookies were read.
    cookies_read: Arc<AtomicUsize>,
}

/// Reads `cookies` (none: the tool cannot tell), counting each read in `read`.
fn reading(cookies: Option<&[(&str, &str)]>, read: &Arc<AtomicUsize>) -> ReadCookies {
    let cookies: Option<Vec<(String, String)>> = cookies.map(|cookies| {
        cookies
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    });
    let read = read.clone();
    Box::new(move || {
        read.fetch_add(1, Ordering::Relaxed);
        Box::pin(ready(cookies.clone()))
    })
}

/// The store's entry of the fixture's address.
fn entry() -> String {
    entry_key(None, URL)
}

impl Fixture {
    fn new() -> Self {
        let heads = Arc::new(MemoryResourceHeadStore::default());
        let bodies = Arc::new(MemoryBodies::default());
        Self {
            store: ResourceStore::new(
                heads.clone(),
                bodies.clone(),
                64 << 20,
                Clock::simulated(1_800_000_000_000),
            ),
            heads,
            bodies,
            none: HeaderMap::new(),
            cookies_read: Arc::default(),
        }
    }

    /// The same stores, as another process sees them: nothing held.
    fn another(&self, bodies: Arc<MemoryBodies>) -> ResourceStore {
        ResourceStore::new(
            self.heads.clone(),
            bodies,
            64 << 20,
            Clock::simulated(1_800_000_000_000),
        )
    }

    fn request(&self) -> Request<'_> {
        Request {
            method: "GET",
            url: URL,
            headers: &self.none,
        }
    }

    async fn answer(&self, context: &str, cookies: &[(&str, &str)]) -> Answer {
        self.answer_of(&self.store, context, cookies).await
    }

    async fn answer_of(
        &self,
        store: &ResourceStore,
        context: &str,
        cookies: &[(&str, &str)],
    ) -> Answer {
        store
            .answer(
                &self.request(),
                &entry(),
                context,
                &reading(Some(cookies), &self.cookies_read),
            )
            .await
    }

    /// Keep `body` as brought by `context`, with `cache_control`.
    async fn keep(&self, context: &str, body: &'static [u8], cache_control: &str) {
        let mut ended = Ended::answered(200);
        ended.headers.insert(
            "cache-control",
            HeaderValue::from_str(cache_control).unwrap(),
        );
        let keeping =
            rules::keeping(&self.request(), &ended, false, false, self.store.now()).expect("kept");
        self.store
            .keep(&entry(), &keeping, Bytes::from_static(body), context)
            .await
            .unwrap();
    }

    async fn head(&self) -> Head {
        self.heads.head(&entry()).await.unwrap().expect("a head")
    }
}

fn brings(answer: &Answer) -> bool {
    matches!(answer, Answer::Bring { .. })
}

#[tokio::test(start_paused = true)]
async fn a_tool_that_cannot_tell_the_cookies_has_its_request_sent() {
    let f = Fixture::new();
    let answer = f
        .store
        .answer(&f.request(), &entry(), "a", &reading(None, &f.cookies_read))
        .await;
    assert!(matches!(answer, Answer::Send));
}

#[tokio::test(start_paused = true)]
async fn a_body_is_given_once_two_contexts_brought_it() {
    let f = Fixture::new();
    assert!(brings(&f.answer("a", &[]).await));
    f.keep("a", BODY, "public, max-age=600").await;
    // The same context's sighting adds nothing; another's is wanted.
    assert!(matches!(f.answer("a", &[]).await, Answer::Send));
    assert!(brings(&f.answer("b", &[]).await));
    f.keep("b", BODY, "public, max-age=600").await;
    assert_eq!(f.head().await.brought_by, ["a", "b"]);

    tokio::time::advance(Duration::from_secs(7)).await;
    let Answer::Serve(served) = f.answer("c", &[]).await else {
        panic!("given from the store");
    };
    assert_eq!(&served.body[..], BODY);
    assert_eq!(served.headers.get("age").unwrap(), "7");
    // Stored once: the second keep found its marker.
    assert_eq!(f.bodies.keys().len(), 1);
    assert!(f.bodies.keys()[0].starts_with("r/"));
}

#[tokio::test(start_paused = true)]
async fn another_body_is_counted_again_from_its_context() {
    let f = Fixture::new();
    f.keep("a", BODY, "public, max-age=600").await;
    f.keep("b", b"console.log(2);", "public, max-age=600").await;
    assert_eq!(f.head().await.brought_by, ["b"]);
    assert!(brings(&f.answer("a", &[]).await));
}

#[tokio::test(start_paused = true)]
async fn a_stale_body_is_not_given_and_not_brought_again() {
    let f = Fixture::new();
    f.keep("a", BODY, "public, max-age=600").await;
    f.keep("b", BODY, "public, max-age=600").await;
    tokio::time::advance(Duration::from_secs(601)).await;
    // The head, kept for as long as it was fresh, is gone with it.
    assert!(brings(&f.answer("c", &[]).await));
}

#[tokio::test(start_paused = true)]
async fn a_body_not_found_as_stored_is_brought_and_stored_again() {
    let f = Fixture::new();
    f.keep("a", BODY, "public, max-age=600").await;
    f.keep("b", BODY, "public, max-age=600").await;
    let digest = f.head().await.kept.digest;
    let lost = Arc::new(MemoryBodies::default());
    let elsewhere = f.another(lost.clone());
    assert!(brings(&f.answer_of(&elsewhere, "c", &[]).await));
    // Its marker is forgotten: the next keep stores it again.
    assert_eq!(f.heads.body_put(&digest).await.unwrap(), None);
}

#[tokio::test(start_paused = true)]
async fn a_body_held_by_another_process_is_read_from_storage() {
    let f = Fixture::new();
    f.keep("a", BODY, "public, max-age=600").await;
    f.keep("b", BODY, "public, max-age=600").await;
    let elsewhere = f.another(f.bodies.clone());
    let Answer::Serve(served) = f.answer_of(&elsewhere, "c", &[]).await else {
        panic!("given from the store");
    };
    assert_eq!(&served.body[..], BODY);
}

#[tokio::test(start_paused = true)]
async fn with_cookies_a_file_not_every_visitors_alike_is_only_sent() {
    let f = Fixture::new();
    // Ten minutes is no day: not every visitor's alike.
    f.keep("a", BODY, "public, max-age=600").await;
    assert!(!f.head().await.kept.every_visitor_alike);
    assert!(matches!(f.answer("b", &[("s", "1")]).await, Answer::Send));
    let Answer::Bring { cookies } = f.answer("b", &[]).await else {
        panic!("brought");
    };
    assert_eq!(cookies, "");
}

#[tokio::test(start_paused = true)]
async fn with_cookies_a_file_every_visitors_alike_is_given() {
    let f = Fixture::new();
    f.keep("a", BODY, "public, max-age=86400").await;
    f.keep("b", BODY, "public, max-age=86400").await;
    assert!(f.head().await.kept.every_visitor_alike);
    assert!(matches!(
        f.answer("c", &[("s", "1")]).await,
        Answer::Serve(_)
    ));
}

#[tokio::test(start_paused = true)]
async fn the_cookies_are_read_only_when_they_decide() {
    let f = Fixture::new();
    let read = || f.cookies_read.load(Ordering::Relaxed);
    // Brought: what it brings is kept by the cookies it went with.
    assert!(brings(&f.answer("a", &[]).await));
    assert_eq!(read(), 1);
    f.keep("a", BODY, "public, max-age=86400").await;
    // Only sent: they decide nothing.
    assert!(matches!(f.answer("a", &[]).await, Answer::Send));
    assert_eq!(read(), 1);
    f.keep("b", BODY, "public, max-age=86400").await;
    // Given, and every visitor's alike: they decide nothing.
    assert!(matches!(
        f.answer("c", &[("s", "1")]).await,
        Answer::Serve(_)
    ));
    assert_eq!(read(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_file_not_every_visitors_alike_is_given_only_without_cookies() {
    let f = Fixture::new();
    f.keep("a", BODY, "public, max-age=600").await;
    f.keep("b", BODY, "public, max-age=600").await;
    assert!(matches!(f.answer("c", &[("s", "1")]).await, Answer::Send));
    assert!(matches!(f.answer("c", &[]).await, Answer::Serve(_)));
    assert_eq!(f.cookies_read.load(Ordering::Relaxed), 2);
}

#[tokio::test(start_paused = true)]
async fn a_head_not_agreed_yet_is_held_until_this_process_keeps() {
    let f = Fixture::new();
    f.keep("a", BODY, "public, max-age=600").await;
    // Read, not agreed yet, and held.
    assert!(brings(&f.answer("b", &[]).await));
    // Another process's context agrees it; this one still holds the head it read.
    let elsewhere = f.another(f.bodies.clone());
    let mut ended = Ended::answered(200);
    ended.headers.insert(
        "cache-control",
        HeaderValue::from_static("public, max-age=600"),
    );
    let keeping = rules::keeping(&f.request(), &ended, false, false, f.store.now()).unwrap();
    elsewhere
        .keep(&entry(), &keeping, Bytes::from_static(BODY), "x")
        .await
        .unwrap();
    assert!(rules::agreed(&f.head().await));
    assert!(brings(&f.answer("c", &[]).await));
    // What this process kept has its head read again: agreed.
    f.keep("c", BODY, "public, max-age=600").await;
    assert!(matches!(f.answer("d", &[]).await, Answer::Serve(_)));
}

#[tokio::test(start_paused = true)]
async fn a_head_whose_policy_does_not_decode_is_not_used() {
    let f = Fixture::new();
    let kept = nr_shared::resources::Kept {
        policy: serde_json::json!({"not": "a policy"}),
        every_visitor_alike: true,
        digest: bodies::digest(BODY),
        body: "r/20261201/x".into(),
    };
    for context in ["a", "b"] {
        f.heads
            .keep(
                &entry(),
                &kept,
                context,
                rules::AGREEING_CONTEXTS,
                Duration::from_secs(600),
                true,
            )
            .await
            .unwrap();
    }
    // Agreed as stored, but its policy says nothing.
    assert!(brings(&f.answer("c", &[]).await));
}
