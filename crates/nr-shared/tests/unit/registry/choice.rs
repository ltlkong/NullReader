use super::*;
use crate::model::EngineClass;
use crate::model::made_up_formats::{DOC, PAGE};
use crate::model::made_up_kinds::{heavy_a, heavy_b, light_a};
use crate::producer::Declaration;

const H: EngineClass = EngineClass::Heavy;
const L: EngineClass = EngineClass::Light;

fn kind(name: &str) -> ScraperKind {
    ScraperKind::parse(name).unwrap()
}

fn registry(kinds: &[(ScraperKind, EngineClass, &[Feature], &[Verb])]) -> Snapshot {
    let mut snap = Snapshot::default();
    for (kind, class, features, verbs) in kinds {
        snap.scrapers.insert(
            kind.clone(),
            Declaration::scraper(*class, features.to_vec(), vec![PAGE], vec![DOC]).acting(verbs),
        );
    }
    snap
}

fn ladder(kinds: &[ScraperKind]) -> Ladder {
    Ladder(kinds.to_vec())
}

fn three() -> Snapshot {
    registry(&[
        (heavy_a(), H, &[Feature::Session], &[]),
        (heavy_b(), H, &[Feature::Session], &[Verb::Click]),
        (kind("heavy-c"), H, &[], &[]),
        (light_a(), L, &[Feature::Session], &[]),
    ])
}

#[test]
fn the_listed_kinds_serve_in_the_ladders_order_across_classes() {
    let snap = three();
    let order = snap.serving(
        Needs::default(),
        &ladder(&[light_a(), heavy_b(), heavy_a()]),
    );
    assert_eq!(
        order,
        [light_a(), heavy_b(), heavy_a()],
        "heavy-c is not listed"
    );
    let order = snap.serving(
        Needs::default(),
        &ladder(&[heavy_a(), heavy_b(), heavy_a()]),
    );
    assert_eq!(order, [heavy_a(), heavy_b()], "a kind serves once");
}

#[test]
fn a_kinds_rung_is_its_first_place_on_the_ladder() {
    let listed = ladder(&[light_a(), heavy_a(), light_a()]);
    assert_eq!(listed.rung(&light_a()), Some(0));
    assert_eq!(listed.rung(&heavy_a()), Some(1));
    assert_eq!(listed.rung(&heavy_b()), None);
}

#[test]
fn a_listed_kind_that_is_not_registered_or_cannot_serve_is_skipped() {
    let snap = three();
    let listed = ladder(&[kind("heavy-gone"), heavy_a(), heavy_b()]);
    assert_eq!(
        snap.serving(Needs::default(), &listed),
        [heavy_a(), heavy_b()]
    );
    let actions = Needs {
        verbs: &[Verb::Click],
        ..Needs::default()
    };
    assert_eq!(snap.serving(actions, &listed), [heavy_b()]);
    let other_format = [Format::from_static("picture-a")];
    let picture = Needs {
        formats: &other_format,
        ..Needs::default()
    };
    assert!(snap.serving(picture, &listed).is_empty());
}

#[test]
fn a_kind_the_ladder_does_not_list_serves_nothing() {
    let snap = three();
    assert!(
        snap.serving(Needs::default(), &ladder(&[kind("heavy-gone")]))
            .is_empty(),
        "no listed kind registered: none, not another"
    );
    let actions = Needs {
        verbs: &[Verb::Click],
        ..Needs::default()
    };
    assert!(
        snap.serving(actions, &ladder(&[heavy_a()])).is_empty(),
        "the listed one cannot: none, though another registered kind could"
    );
    assert_eq!(
        snap.serving(Needs::default(), &ladder(&[heavy_b()])),
        [heavy_b()],
        "the kinds it does not list serve none"
    );
    assert!(
        snap.serving(Needs::default(), &Ladder::default())
            .is_empty(),
        "an empty ladder serves nothing"
    );
}
