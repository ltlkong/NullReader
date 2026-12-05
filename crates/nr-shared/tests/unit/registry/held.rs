use std::time::Duration;

use super::*;
use crate::model::made_up_formats::{DOC, PAGE, TEXT_A};
use crate::model::{EngineClass, Feature, FormatSpec, ScraperKind, ScraperStatus, WarmKey};
use crate::producer::Declaration;

fn kind(name: &str) -> ScraperKind {
    ScraperKind::parse(name).unwrap()
}

fn scraper(name: &str, class: EngineClass, outputs: Vec<FormatSpec>) -> Registration {
    Registration::Scraper {
        instance: format!("{name}-1"),
        scraper: kind(name),
        declaration: Declaration::scraper(class, vec![Feature::Proxy], vec![PAGE], outputs),
        status: ScraperStatus::default(),
    }
}

fn parser(name: &str, instance: &str, outputs: Vec<FormatSpec>) -> Registration {
    Registration::Parser {
        instance: format!("{name}-{instance}"),
        parser: name.into(),
        declaration: Declaration::parser([(PAGE, outputs)]),
    }
}

fn status(warm: &[&str], active: u32) -> ScraperStatus {
    ScraperStatus {
        warm: warm
            .iter()
            .map(|origin| WarmKey {
                origin: (*origin).to_string(),
                exit: None,
            })
            .collect(),
        active,
        capacity: 4,
    }
}

/// What is held follows what instances say.
#[test]
fn what_is_held_follows_what_is_said_and_expires_without_beats() {
    let t0 = Instant::now();
    let ttl = LIFE;
    let mut live = Live::default();
    let light = scraper("light-a", EngineClass::Light, vec![DOC]);
    let key = light.key();
    let up = Said::Up {
        registration: light,
    };
    assert_eq!(live.hear(up, t0), Applied::Changed);
    assert_eq!(live.earliest_expiry(), Some(t0 + ttl));

    let beat = |active| Said::Beat {
        key: key.clone(),
        status: Some(status(&["https://a.com"], active)),
    };
    let t1 = t0 + Duration::from_secs(2);
    assert_eq!(live.hear(beat(1), t1), Applied::Changed, "a new status");
    assert_eq!(
        live.hear(beat(1), t1),
        Applied::Same,
        "only the expiry moved"
    );
    assert_eq!(live.earliest_expiry(), Some(t1 + ttl));
    let snap = live.snapshot();
    let warm = snap.warm_on("https://a.com", &kind("light-a"));
    assert_eq!((warm[0].instance.as_str(), warm[0].free), ("light-a-1", 3));
    assert!(
        snap.warm_on("https://a.com", &kind("heavy-a")).is_empty(),
        "another kind's"
    );

    let stranger = Said::Beat {
        key: "nr:reg:scraper:light-a:other".into(),
        status: None,
    };
    assert_eq!(
        live.hear(stranger, t1),
        Applied::Unknown("nr:reg:scraper:light-a:other".into())
    );

    assert!(!live.expire(t1 + ttl - Duration::from_millis(1)));
    assert!(live.expire(t1 + ttl), "no beat for its time to live: gone");
    assert!(live.snapshot().scrapers.is_empty());
    assert_eq!(live.earliest_expiry(), None);

    let parser = parser("parser-a", "1", vec![TEXT_A]);
    let parser_key = parser.key();
    live.hear(
        Said::Up {
            registration: parser,
        },
        t1,
    );
    assert_eq!(
        live.hear(Said::Down { key: parser_key }, t1),
        Applied::Changed
    );
    assert!(live.snapshot().parsers.is_empty());
}
