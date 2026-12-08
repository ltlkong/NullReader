use super::*;
use crate::model::made_up_formats::{DOC, PAGE, PICTURE, TEXT_A, TEXT_B};
use crate::model::{ScraperStatus, Verb, WarmKey};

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

#[test]
fn declarations_are_read_back_from_the_wire() {
    let regs = [
        scraper("light-a", EngineClass::Light, vec![DOC]),
        scraper("heavy-a", EngineClass::Heavy, vec![DOC, PICTURE]),
        parser("parser-a", "2", vec![TEXT_A]),
        parser("parser-a", "1", vec![TEXT_A]),
        parser("parser-b", "1", vec![TEXT_B]),
        // Accepts a kind no scraper outputs: none of its formats can be served.
        Registration::Parser {
            instance: "ocr-1".into(),
            parser: "ocr".into(),
            declaration: Declaration::parser([(
                crate::model::ContentKind::from_static("scan-a"),
                vec![FormatSpec::new("words-a", "txt", "text/plain", true)],
            )]),
        },
    ]
    .map(|r| serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap());
    let snap = Snapshot::build(regs.to_vec());
    let parsers: Vec<&str> = snap.parsers.keys().map(String::as_str).collect();
    assert_eq!(parsers, ["ocr", "parser-a", "parser-b"], "one per type");
    assert_eq!(snap.formats(), vec![DOC, PICTURE, TEXT_A, TEXT_B]);
    let (light, heavy) = (kind("light-a"), kind("heavy-a"));
    let f = |spec: &FormatSpec| spec.format.clone();
    assert!(snap.serves(&light, &f(&TEXT_A)));
    assert!(!snap.serves(&light, &f(&PICTURE)));
    assert!(!snap.serves(&kind("heavy-b"), &f(&DOC)));
    let formats = [f(&PICTURE), f(&TEXT_B)];
    let needs = Needs {
        features: &[Feature::Proxy],
        formats: &formats,
        ..Needs::default()
    };
    assert!(snap.kind_supports(&heavy, needs));
    let click = Needs {
        verbs: &[Verb::Click],
        ..Needs::default()
    };
    assert!(!snap.kind_supports(&heavy, click));
    assert_eq!(
        (snap.class_of(&light), snap.class_of(&kind("heavy-b"))),
        (Some(EngineClass::Light), None)
    );
    assert_eq!(snap.kinds_of(EngineClass::Heavy), vec![&heavy]);
    let work = snap.assign(&light, &[f(&DOC), f(&TEXT_B)]).unwrap();
    assert_eq!(work.own, vec![f(&DOC)]);
    assert_eq!(work.conversions[0].parser, "parser-b");
}

/// Instances of one kind that declare differently (a rolling deploy): the kind is what all of them
/// can do.
#[test]
fn a_kind_declares_what_every_live_instance_of_it_declares() {
    let instance = |n: &str, features: Vec<Feature>, verbs: &[Verb], outputs: Vec<FormatSpec>| {
        Registration::Scraper {
            instance: format!("heavy-a-{n}"),
            scraper: kind("heavy-a"),
            declaration: Declaration::scraper(EngineClass::Heavy, features, vec![PAGE], outputs)
                .acting(verbs),
            status: ScraperStatus::default(),
        }
    };
    let snap = Snapshot::build(vec![
        instance(
            "1",
            vec![Feature::Proxy],
            &[Verb::Click],
            vec![DOC, PICTURE],
        ),
        instance("2", vec![Feature::Proxy], &[], vec![DOC]),
    ]);
    let heavy = kind("heavy-a");
    assert!(snap.serves(&heavy, &DOC.format));
    assert!(
        !snap.serves(&heavy, &PICTURE.format),
        "one instance makes none"
    );
    let click = Needs {
        verbs: &[Verb::Click],
        ..Needs::default()
    };
    assert!(
        !snap.kind_supports(&heavy, click),
        "one instance cannot click"
    );
    let proxy = Needs {
        features: &[Feature::Proxy],
        ..Needs::default()
    };
    assert!(snap.kind_supports(&heavy, proxy));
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

#[test]
fn a_scraper_is_said_in_full_again_only_when_routing_to_it_changes() {
    let at = |warm: &[&str], active| status(warm, active);
    assert!(at(&["https://a.com"], 1).routes_as(&at(&["https://a.com"], 3)));
    assert!(
        !at(&["https://a.com"], 3).routes_as(&at(&["https://a.com"], 4)),
        "full"
    );
    assert!(
        !at(&[], 1).routes_as(&at(&["https://a.com"], 1)),
        "a warm page"
    );
}
