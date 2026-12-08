//! The template store against a real Valkey.

use redis::AsyncCommands;
use tokio_util::sync::CancellationToken;
use url::Url;
use url_templates::{AddressShape, Template};

use super::*;
use crate::stores::{self, BusError, Heard};
use crate::time::Clock;
use crate::valkey::{Kv, ValkeyTemplateStore, keys};

const ORIGIN: &str = "https://tpl-smoke.example";

/// The page at `path` of the origin, by itself, of the fingerprint `[1, 2]`.
fn page(path: &str) -> Template {
    let url = Url::parse(ORIGIN).unwrap().join(path).unwrap();
    let shape = AddressShape::of(&url);
    Template {
        segments: shape.segments.into_iter().map(Some).collect(),
        names: shape.names,
        fingerprint: vec![1, 2],
        pages: 1,
    }
}

/// When `field` of `key` expires (unix ms; -1: never by itself).
async fn field_expires(kv: &Kv, key: &str, field: &str) -> i64 {
    let at: Vec<i64> = kv.conn().hpexpire_time(key, field).await.unwrap();
    at[0]
}

#[tokio::test]
#[ignore = "needs Valkey: set NR_TEMPLATES_SMOKE_VALKEY"]
async fn a_filing_is_conditional_on_the_version_heard_as_written_and_each_template_expires_by_itself()
 {
    let url = std::env::var("NR_TEMPLATES_SMOKE_VALKEY").expect("NR_TEMPLATES_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let key = keys::templates(ORIGIN);
    let _: () = kv.conn().del(&key).await.unwrap();
    let store = ValkeyTemplateStore::new(kv.clone());
    let shutdown = CancellationToken::new();
    let (hear, mut heard) = stores::changes();
    store.follow(shutdown.clone(), hear);
    assert!(matches!(heard.recv().await, Some(Heard::Subscribed)));
    let now = Clock::Wall.now_ms();
    let one_page = ONE_PAGE_KEPT_MS;
    let merged = MERGED_KEPT_MS;

    assert_eq!(
        store.read(ORIGIN).await.unwrap(),
        OriginTemplates::default()
    );
    // A page by itself: its template kept a day, and the hash with it.
    let first = filed(ORIGIN, &OriginTemplates::default(), &page("p/1"), now);
    assert!(store.write(ORIGIN, 0, &first).await.unwrap());
    assert!(
        !store.write(ORIGIN, 0, &first).await.unwrap(),
        "filed since"
    );
    assert_eq!(
        field_expires(&kv, &key, &first.id).await,
        (now + one_page) as i64
    );
    let hash_expires: i64 = kv.conn().pexpire_time(&key).await.unwrap();
    assert_eq!(hash_expires, (now + one_page) as i64);
    assert_eq!(
        field_expires(&kv, &key, VERSION_FIELD).await,
        -1,
        "the version never by itself"
    );

    // Another page of its shape merges into it: kept a week, renewed.
    let lone = file(&store, ORIGIN, &page("other/x/y"), now + 1)
        .await
        .unwrap();
    let into = file(&store, ORIGIN, &page("p/2"), now + 2).await.unwrap();
    assert_eq!(into.id, first.id);
    assert_eq!(into.template.text(), "/p/{a}");
    assert_eq!(
        field_expires(&kv, &key, &into.id).await,
        (now + 2 + merged) as i64
    );
    assert_eq!(
        field_expires(&kv, &key, &lone.id).await,
        (now + 1 + one_page) as i64,
        "each template its own"
    );
    let hash_expires: i64 = kv.conn().pexpire_time(&key).await.unwrap();
    assert_eq!(
        hash_expires,
        (now + 2 + merged) as i64,
        "the latest of them"
    );
    // The one-page template filed again keeps the hash's later expiry.
    file(&store, ORIGIN, &page("other/x/y"), now + 3)
        .await
        .unwrap();
    let hash_expires: i64 = kv.conn().pexpire_time(&key).await.unwrap();
    assert_eq!(hash_expires, (now + 2 + merged) as i64);

    // What a holder applies, filing by filing, is what a reader reads.
    let mut held = OriginTemplates::default();
    for _ in 0..4 {
        let Some(Heard::Change(change)) = heard.recv().await else {
            panic!("a filing is heard")
        };
        assert_eq!(change.origin, ORIGIN);
        assert_eq!(held.apply(change.version, &change.template), Applied::Yes);
    }
    let read = store.read(ORIGIN).await.unwrap();
    assert_eq!(read, held);
    assert_eq!(read.version, 4);
    assert_eq!(read.templates.len(), 2);

    // A template whose expiry has come is gone at once; the version stays.
    let gone = StoredTemplate {
        forgotten_at_ms: 1,
        ..filed(ORIGIN, &read, &page("q/x/y/z"), now + 4)
    };
    assert!(store.write(ORIGIN, 4, &gone).await.unwrap());
    let left = store.read(ORIGIN).await.unwrap();
    assert_eq!(left.version, 5);
    assert_eq!(left.templates, read.templates);
    shutdown.cancel();
    let _: () = kv.conn().del(&key).await.unwrap();
}

/// A template or a version that does not read fails the read with its key, and a change heard that
/// does not read is missed.
#[tokio::test]
#[ignore = "needs Valkey: set NR_TEMPLATES_SMOKE_VALKEY"]
async fn what_does_not_read_is_the_error_naming_it_and_a_change_is_read_again() {
    let url = std::env::var("NR_TEMPLATES_SMOKE_VALKEY").expect("NR_TEMPLATES_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let origin = "https://tpl-smoke-unread.example";
    let key = keys::templates(origin);
    let store = ValkeyTemplateStore::new(kv.clone());
    let shutdown = CancellationToken::new();
    let (hear, mut heard) = stores::changes();
    store.follow(shutdown.clone(), hear);
    assert!(matches!(heard.recv().await, Some(Heard::Subscribed)));

    for (field, value) in [("tpl_x", "not json"), (VERSION_FIELD, "three")] {
        let _: () = kv.conn().del(&key).await.unwrap();
        let _: () = kv.conn().hset(&key, field, value).await.unwrap();
        match store.read(origin).await {
            Err(BusError::Decode {
                key: named, what, ..
            }) => {
                assert_eq!(named, key);
                assert!(what.starts_with(field), "{what}");
            }
            other => panic!("{other:?}"),
        }
    }

    let _: () = kv
        .conn()
        .publish(
            keys::CH_HELD_TEMPLATES,
            format!("filed\t{origin}\tthree\t{{}}"),
        )
        .await
        .unwrap();
    assert!(matches!(heard.recv().await, Some(Heard::Subscribed)));

    shutdown.cancel();
    let _: () = kv.conn().del(&key).await.unwrap();
}
