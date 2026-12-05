//! What a site keeps of a selector reads back at the first place that keeps any of its fields, and
//! is forgotten its keep after it was last written, by the clock.

use super::*;
use crate::time::Clock;

const NOW: u64 = 1_790_000_000_000;
const ORIGIN: &str = "https://shop.example";

fn trace(text: &str) -> ElementTrace {
    ElementTrace {
        tag: "span".into(),
        attributes: BTreeMap::from([("class".into(), "price".into())]),
        text: text.into(),
        path: "html body div span".into(),
        place: "1.0.2".into(),
        parent: Some(ParentTrace {
            tag: "div".into(),
            attributes: BTreeMap::new(),
        }),
        siblings: "h2 a".into(),
        children: String::new(),
    }
}

#[tokio::test(start_paused = true)]
async fn kept_fields_read_back_at_the_first_place_keeping_them_until_their_keep_ends() {
    let clock = Clock::simulated(NOW);
    let store = MemoryElementTraceStore::new(clock);
    let price = selector_key(Query::Css(".price"));
    let title = selector_key(Query::Css("h1"));
    assert_ne!(price, selector_key(Query::XPath(".price")));
    let until = NOW + KEPT_MS;
    let places = ["tpl_1".to_string(), "/p/{}".to_string()];
    store
        .keep(
            ORIGIN,
            "/p/{}",
            &[LearnedElement {
                selector: price.clone(),
                trace: Some(trace("$5")),
                presence: Some(Presence::Missed),
            }],
            until,
        )
        .await
        .unwrap();
    store
        .keep(
            ORIGIN,
            "tpl_1",
            &[LearnedElement {
                selector: title.clone(),
                trace: None,
                presence: Some(Presence::Optional),
            }],
            until,
        )
        .await
        .unwrap();

    let kept = store
        .read(ORIGIN, &places, &[price.clone(), title.clone()])
        .await
        .unwrap();
    assert_eq!(
        kept[0],
        KeptElement {
            trace: Some(KeptTrace {
                trace: trace("$5"),
                forgotten_at_ms: until,
            }),
            presence: Some(Presence::Missed),
            place: 1,
        }
    );
    assert_eq!(
        kept[1],
        KeptElement {
            trace: None,
            presence: Some(Presence::Optional),
            place: 0,
        }
    );

    tokio::time::advance(std::time::Duration::from_millis(KEPT_MS)).await;
    let forgotten = store.read(ORIGIN, &places, &[price, title]).await.unwrap();
    assert_eq!(forgotten, vec![KeptElement::default(); 2]);
}
