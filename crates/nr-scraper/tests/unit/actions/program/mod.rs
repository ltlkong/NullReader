use super::*;

fn program(yaml: &str) -> Program {
    serde_saphyr::from_str(yaml).unwrap()
}

#[test]
fn a_program_is_on_each_thing_it_names() {
    let set = Set::new(vec![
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
    assert_eq!(ids(consent, &Verb::ALL), ["a", "b"]);
    let elsewhere = Seen {
        url: "https://a.example/",
        ..consent
    };
    assert_eq!(ids(elsewhere, &Verb::ALL), ["a"]);
    assert!(ids(consent, &[Verb::Select]).is_empty(), "no click");
    let market = Seen {
        check: Some("choose-market"),
        ..consent
    };
    assert_eq!(ids(market, &Verb::ALL), ["c"]);
    let steps = set
        .matching(&market, &Verb::ALL)
        .next()
        .unwrap()
        .steps("DE");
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
    let e = Set::new(vec![program(&format!("id: a\non: {{}}\n{click}"))]).unwrap_err();
    assert!(e.contains("names no check"), "{e}");
    let e = Set::new(vec![program(&format!(
        "id: a\non: {{ site: '(' }}\n{click}"
    ))])
    .unwrap_err();
    assert!(e.contains("no pattern"), "{e}");
    let e = Set::new(vec![program(&format!(
        "id: a\non: {{ check: consent, present: 'div[' }}\n{click}"
    ))])
    .unwrap_err();
    assert!(
        e.contains("`on.present` \"div[\" is no CSS selector"),
        "{e}"
    );
    let twice = program(&format!("id: a\non: {{ check: consent }}\n{click}"));
    let e = Set::new(vec![twice.clone(), twice]).unwrap_err();
    assert!(e.contains("written twice"), "{e}");
    let wait = program("id: a\non: { check: consent }\nsteps: [{ type: wait, ms: 5 }]");
    assert!(Set::new(vec![wait]).unwrap_err().contains("fixed time"));
}
