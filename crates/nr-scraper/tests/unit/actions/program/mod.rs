use super::*;
use strum::VariantArray as _;

fn program(yaml: &str) -> Program {
    serde_saphyr::from_str(yaml).unwrap()
}

/// The base seed's strokes.
const STROKES: crate::actions::pace::Strokes = crate::actions::pace::Strokes {
    count: 3,
    over: [0.3, 0.7],
    pause_ms: 200,
};

/// The `programs`, checked, with the base seed's strokes.
fn set(programs: Vec<Program>) -> Result<Set, String> {
    Set::new(programs, STROKES)
}

#[test]
fn a_program_is_on_each_thing_it_names() {
    let set = set(vec![
        program("id: a\non: { check: consent }\nsteps: [{ type: click, selector: '#a' }]"),
        program(
            "id: b\non: { check: consent, site: '^https://b\\.example/' }\nsteps: [{ type: click, selector: '#b' }]",
        ),
        program(
            "id: c\non: { check: choose-market }\nsteps: [{ type: select, selector: select, value: '{country}' }]",
        ),
    ])
    .unwrap();
    let ids = |seen: Seen<'_>, can: &[Verb]| {
        set.matching(&seen, can)
            .map(|r| r.program.id.clone())
            .collect::<Vec<_>>()
    };
    let consent = Seen {
        check: Some("consent"),
        url: "https://b.example/x",
        ..Seen::default()
    };
    assert_eq!(ids(consent, Verb::VARIANTS), ["a", "b"]);
    let elsewhere = Seen {
        url: "https://a.example/",
        ..consent
    };
    assert_eq!(ids(elsewhere, Verb::VARIANTS), ["a"]);
    assert!(ids(consent, &[Verb::Select]).is_empty(), "no click");
    let market = Seen {
        check: Some("choose-market"),
        ..consent
    };
    assert_eq!(ids(market, Verb::VARIANTS), ["c"]);
    let steps = set
        .matching(&market, Verb::VARIANTS)
        .next()
        .unwrap()
        .steps(Some(Country::from_static("DE")));
    assert_eq!(
        steps,
        [Action::Select {
            selector: "select".into(),
            value: COUNTRY.into(),
            optional: false,
        }],
        "the option for the country is the runner's to choose"
    );
}

#[test]
fn a_set_refuses_what_could_never_run_or_match() {
    let click = "steps: [{ type: click, selector: '#a' }]";
    let e = set(vec![program(&format!("id: a\non: {{}}\n{click}"))]).unwrap_err();
    assert!(e.contains("names no check"), "{e}");
    let e = set(vec![program(&format!(
        "id: a\non: {{ site: '(' }}\n{click}"
    ))])
    .unwrap_err();
    assert!(e.contains("no pattern"), "{e}");
    let e = set(vec![program(&format!(
        "id: a\non: {{ check: consent, present: ' ' }}\n{click}"
    ))])
    .unwrap_err();
    assert!(e.contains("`on.present` is empty"), "{e}");
    // A selector is read by the page's own engine as the program runs, not when it is taken.
    assert!(
        set(vec![program(&format!(
            "id: a\non: {{ check: consent, present: 'div[' }}\n{click}"
        ))])
        .is_ok()
    );
    let twice = program(&format!("id: a\non: {{ check: consent }}\n{click}"));
    let e = set(vec![twice.clone(), twice]).unwrap_err();
    assert!(e.contains("written twice"), "{e}");
    let wait = program("id: a\non: { check: consent }\nsteps: [{ type: wait, ms: 5 }]");
    assert!(set(vec![wait]).unwrap_err().contains("fixed time"));
}
