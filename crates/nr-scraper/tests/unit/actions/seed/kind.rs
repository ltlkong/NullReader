use std::path::Path;

use super::super::dirs::read_dirs;
use super::*;

fn named(name: &str, docs: &[(&str, &str)]) -> NamedSet {
    NamedSet {
        name: name.into(),
        docs: docs
            .iter()
            .map(|(n, t)| (n.to_string(), t.to_string()))
            .collect(),
    }
}

const ONE: &str = "- id: a\n  on: { check: consent }\n  steps: [{ type: click, selector: '#a' }]\n";

#[test]
fn sets_merge_in_order_and_errors_name_the_set_and_file() {
    let more =
        "- id: b\n  on: { check: choose-market }\n  steps: [{ type: click, selector: '#b' }]\n";
    let merged = ActionSeed::merge(&[
        named("base", &[("consent.yaml", ONE)]),
        named("more", &[("market.yaml", more)]),
    ])
    .unwrap();
    let ids: Vec<_> = merged.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    let set = ActionSeed::compile(merged).unwrap();
    assert_eq!(set.len(), 2);
    // An id written twice anywhere is refused when the sets are taken.
    let twice = ActionSeed::merge(&[
        named("base", &[("consent.yaml", ONE)]),
        named("more", &[("market.yaml", ONE)]),
    ])
    .unwrap();
    let e = ActionSeed::compile(twice).unwrap_err();
    assert!(e.contains("\"a\" is written twice"), "{e}");
    let e = ActionSeed::merge(&[named("more", &[("consent.yaml", "- id: [")])]).unwrap_err();
    assert!(e.starts_with("more/consent.yaml: "), "{e}");
    assert!(ActionSeed::merge(&[named("none", &[])]).unwrap().is_empty());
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
