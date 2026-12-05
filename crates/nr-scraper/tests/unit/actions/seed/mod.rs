//! The base's action programs (`seed/scraper/actions/`) load and check, and every kind of check
//! they are on is one the judge's base seed declares.

use std::path::Path;

use serde::Deserialize;

#[derive(Deserialize)]
struct Check {
    id: String,
}

#[test]
fn the_base_programs_load_and_are_on_the_judges_checks() {
    let seed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../seed");
    let set = super::dirs::read_dirs(&[&seed.join("scraper/actions")]).unwrap();
    assert!(set.len() >= 6, "{} programs", set.len());
    let checks: Vec<Check> = serde_saphyr::from_str(
        &std::fs::read_to_string(seed.join("scraper/judge/checks.yaml")).unwrap(),
    )
    .unwrap();
    for program in set.programs() {
        let check = program
            .on
            .check
            .as_deref()
            .expect("every base program names its check");
        assert!(
            checks.iter().any(|c| c.id == check),
            "{}: check {check:?} is not the judge's",
            program.id
        );
    }
}
