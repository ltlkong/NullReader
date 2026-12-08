use std::path::Path;

use super::super::dirs::read_dirs;
use super::*;

fn named(name: &str, docs: &[(&str, &str)]) -> NamedSet {
    NamedSet {
        name: name.into(),
        files: docs
            .iter()
            .map(|(n, t)| (n.to_string(), t.to_string()))
            .collect(),
    }
}

const ONE: &str = "- id: a\n  on: { check: consent }\n  steps: [{ type: click, selector: '#a' }]\n";

const HAND: &str = "strokes: { count: 3, over: [0.3, 0.7], pause_ms: 200 }\n";

#[test]
fn sets_merge_in_order_and_errors_name_the_set_and_file() {
    let more =
        "- id: b\n  on: { check: choose-market }\n  steps: [{ type: click, selector: '#b' }]\n";
    let merged = ActionSeed::merge(&[
        named("base", &[("consent.yaml", ONE), ("hand.yaml", HAND)]),
        named("more", &[("market.yaml", more)]),
    ])
    .unwrap();
    let ids: Vec<_> = merged.programs.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    let set = ActionSeed::compile(merged).unwrap();
    assert_eq!(set.len(), 2);
    // An id written twice anywhere is refused when the sets are taken.
    let twice = ActionSeed::merge(&[
        named("base", &[("consent.yaml", ONE), ("hand.yaml", HAND)]),
        named("more", &[("market.yaml", ONE)]),
    ])
    .unwrap();
    let e = ActionSeed::compile(twice).unwrap_err();
    assert!(e.contains("\"a\" is written twice"), "{e}");
    let e = ActionSeed::merge(&[named("more", &[("consent.yaml", "- id: [")])]).unwrap_err();
    assert!(e.starts_with("more/consent.yaml: "), "{e}");
    let none = ActionSeed::merge(&[named("none", &[])]).unwrap();
    assert!(none.programs.is_empty() && none.hand.is_none());
}

/// One set holds the hand's seed: none holding it, two, or strokes a hand does not make are
/// refused.
#[test]
fn one_set_holds_the_hands_strokes() {
    let merged = ActionSeed::merge(&[named("base", &[("hand.yaml", HAND)])]).unwrap();
    let strokes = ActionSeed::compile(merged).unwrap().strokes();
    assert_eq!((strokes.count, strokes.over, strokes.pause_ms), (3, [0.3, 0.7], 200));
    let e = ActionSeed::compile(ActionSeed::merge(&[named("base", &[("consent.yaml", ONE)])]).unwrap())
        .unwrap_err();
    assert_eq!(e, "no set holds hand.yaml");
    let e = ActionSeed::merge(&[
        named("base", &[("hand.yaml", HAND)]),
        named("more", &[("hand.yaml", HAND)]),
    ])
    .unwrap_err();
    assert_eq!(e, "hand.yaml is in two seed sets: base and more");
    for (strokes, why) in [
        ("{ count: 0, over: [0.3, 0.7], pause_ms: 200 }", "count"),
        ("{ count: 3, over: [0.7, 0.3], pause_ms: 200 }", "over"),
        ("{ count: 3, over: [0.3, 1.5], pause_ms: 200 }", "over"),
    ] {
        let hand = format!("strokes: {strokes}\n");
        let merged = ActionSeed::merge(&[named("base", &[("hand.yaml", &hand)])]).unwrap();
        let e = ActionSeed::compile(merged).unwrap_err();
        assert!(e.starts_with(&format!("strokes: {why}")), "{e}");
    }
}

#[test]
fn the_base_directory_is_a_set() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../seed/scraper/actions");
    let set = read_dirs(&[&base]).unwrap();
    assert!(
        set.programs()
            .any(|p| p.on.check.as_deref() == Some("consent"))
    );
}
