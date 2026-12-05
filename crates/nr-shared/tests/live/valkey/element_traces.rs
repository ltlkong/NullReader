//! The element traces against a real Valkey.

use std::collections::BTreeMap;

use redis::AsyncCommands;

use super::*;
use crate::element_traces::{KEPT_MS, selector_key};
use crate::model::Query;
use crate::time::Clock;

const ORIGIN: &str = "https://element-traces-smoke.example";

/// A trace and a presence kept at a place read back at it, with when the trace is forgotten.
#[tokio::test]
#[ignore = "needs Valkey: set NR_ELEMENT_TRACES_SMOKE_VALKEY"]
async fn kept_fields_read_back_with_their_time_and_are_forgotten_at_it() {
    let url =
        std::env::var("NR_ELEMENT_TRACES_SMOKE_VALKEY").expect("NR_ELEMENT_TRACES_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let _: () = kv.conn().del(keys::element_traces(ORIGIN)).await.unwrap();
    let store = ValkeyElementTraceStore::new(kv.clone());
    let price = selector_key(Query::Css(".price"));
    let gone = selector_key(Query::XPath("//h1"));
    let trace = ElementTrace {
        tag: "span".into(),
        attributes: BTreeMap::from([("class".into(), "price".into())]),
        text: "$5".into(),
        path: "html body span".into(),
        place: "1.0".into(),
        parent: None,
        siblings: String::new(),
        children: String::new(),
    };
    let now = Clock::Wall.now_ms();
    let until = now + KEPT_MS;
    store
        .keep(
            ORIGIN,
            "/p/{}",
            &[LearnedElement {
                selector: price.clone(),
                trace: Some(trace.clone()),
                presence: Some(Presence::Optional),
            }],
            until,
        )
        .await
        .unwrap();
    // Written already past its time: forgotten at once.
    store
        .keep(
            ORIGIN,
            "/p/{}",
            &[LearnedElement {
                selector: gone.clone(),
                trace: Some(trace.clone()),
                presence: None,
            }],
            now - 1,
        )
        .await
        .unwrap();

    let places = ["tpl_none".to_string(), "/p/{}".to_string()];
    let kept = store.read(ORIGIN, &places, &[price, gone]).await.unwrap();
    assert_eq!(
        kept[0],
        KeptElement {
            trace: Some(KeptTrace {
                trace,
                forgotten_at_ms: until,
            }),
            presence: Some(Presence::Optional),
            place: 1,
        }
    );
    assert_eq!(kept[1], KeptElement::default());
    let _: () = kv.conn().del(keys::element_traces(ORIGIN)).await.unwrap();
}

/// A trace that does not read as a trace fails the read with its key, as what every store holds
/// does.
#[tokio::test]
#[ignore = "needs Valkey: set NR_ELEMENT_TRACES_SMOKE_VALKEY"]
async fn a_trace_that_does_not_decode_fails_the_read() {
    let url =
        std::env::var("NR_ELEMENT_TRACES_SMOKE_VALKEY").expect("NR_ELEMENT_TRACES_SMOKE_VALKEY");
    let kv = Kv::connect(&url).await.unwrap();
    let key = keys::element_traces(ORIGIN);
    let _: () = kv.conn().del(&key).await.unwrap();
    let price = selector_key(Query::Css(".price"));
    let field = format!("/p/{{}} {price} trace");
    let until = Clock::Wall.now_ms() + KEPT_MS;
    let _: i64 = redis::cmd("HSETEX")
        .arg(&key)
        .arg("PXAT")
        .arg(until)
        .arg("FIELDS")
        .arg(1)
        .arg(&field)
        .arg("{\"tag\":1}")
        .query_async(&mut kv.conn())
        .await
        .unwrap();
    let store = ValkeyElementTraceStore::new(kv.clone());
    let err = store
        .read(ORIGIN, &["/p/{}".to_string()], &[price])
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BusError::Decode { key: named, .. } if named.ends_with(&field)),
        "{err:?}"
    );
    let _: () = kv.conn().del(&key).await.unwrap();
}
