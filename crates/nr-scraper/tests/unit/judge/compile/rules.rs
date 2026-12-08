use super::*;

/// The rules compiled, their tree conditions by a page set of the test's own.
fn compile(rules: Vec<Rule>, checks: &Checks) -> Result<RuleSet, RuleError> {
    compile_reading(rules, checks, &Conditions::new())
}

/// The rules compiled with the named conditions `conditions` (conditions.yaml's).
fn compile_reading(
    rules: Vec<Rule>,
    checks: &Checks,
    conditions: &Conditions,
) -> Result<RuleSet, RuleError> {
    let probe = crate::judge::seed::ProbeParams {
        shown_counted: 1,
        loader_text_max: 1,
        rewrites_animated: 1,
        loaders: crate::judge::seed::Loaders {
            named: "loader".into(),
            controls: "button".into(),
        },
    };
    let lists = [
        ("hiding-markup", "[hidden]"),
        ("drawn-content", "img"),
        ("declared-loaders", "progress"),
        ("page-frame", "header"),
        ("tab-panels", "[role=tabpanel]"),
    ]
    .into_iter()
    .map(|(id, css)| (id.to_string(), css.to_string()))
    .collect();
    let mut pages = PageSet::new(crate::judge::tree::packages(), lists, &probe).unwrap();
    RuleSet::compile(rules, checks, &mut pages, conditions)
}

fn rule(json: &str) -> Rule {
    serde_json::from_str(json).unwrap()
}

/// The checks the tests' rules name.
fn names() -> Checks {
    let check = |id: &'static str| {
        let id = CheckId::from_static(id);
        let passes = crate::judge::seed::Passes::ByActing;
        (id.clone(), Check { id, passes })
    };
    [check("passes-by-itself"), check("choose-market")].into()
}

fn err(json: &str) -> String {
    compile(vec![rule(json)], &names()).unwrap_err().to_string()
}

#[test]
fn a_bad_rule_is_named() {
    for (json, says) in [
        (
            r#"{"id":"x","means":"blocked","when":[{"fact":"title","at_least":1}]}"#,
            "fact `title` takes matches",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"fact":"scripts","at_most":5,"percent_of":"title"}]}"#,
            "a share (percent_of) of another count",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"fact":"has_h1","is":3}]}"#,
            "fact `has_h1` takes is: true|false",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"fact":"ids","is":true}]}"#,
            "fact `ids` takes",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"fact":"title","matches":"(a"}]}"#,
            "pattern \"(a\"",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"fact":"title","matches":"(?=a)"}]}"#,
            "look-around",
        ),
        (
            r#"{"id":"x","means":"blocked","check":"captcha","when":[{"status":403}]}"#,
            "check `captcha` goes only with",
        ),
        (r#"{"id":"x","when":[{"status":403}]}"#, "names its vendor"),
        (r#"{"id":"x","means":"blocked","when":[]}"#, "lists nothing"),
        (
            r#"{"id":"X","means":"blocked","when":[{"status":1}]}"#,
            "an id is",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"status":42}]}"#,
            "100 to 999",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"header":{"name":"a b"}}]}"#,
            "no header name",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"css":"a > > b"}]}"#,
            "selector \"a > > b\"",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"xpath":"css(concat('a','b'))"}]}"#,
            "css() takes its selector written as a string",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"xpath":"matches(., '(a')"}]}"#,
            "pattern \"(a\"",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"xpath":"nope(1)"}]}"#,
            "no function `nope()`",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"xpath":"$nope > 1"}]}"#,
            "`$nope` is no condition",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"xpath":"count(css('a')"}]}"#,
            "left open",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"seen":"a:is(b)"}]}"#,
            "seen \"a:is(b)\"",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"seen":"[a=b"}]}"#,
            "left open",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"empty":"ul > li"}]}"#,
            "an element by itself",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"named":"(a"}]}"#,
            "pattern \"(a\"",
        ),
        (
            r#"{"id":"x","means":"blocked","when":[{"body":{"matches":"(a"}}]}"#,
            "pattern \"(a\"",
        ),
        (
            r#"{"id":"x","means":"blocked","of":"own-request","when":[{"status":403},{"not":{"fact":"title","matches":"a"}}]}"#,
            "an own request has no `fact`",
        ),
    ] {
        let e = err(json);
        assert!(
            e.starts_with("rule \"x\": ") || e.starts_with("rule \"X\": "),
            "{e}"
        );
        assert!(e.contains(says), "{json}: {e}");
    }
}

#[test]
fn rules_are_ordered_by_id_and_slots_numbered() {
    let a = rule(
        r#"{"id":"b","means":"blocked","when":[{"fact":"title","matches":"a"},{"not":{"fact":"ids","has":"x"}}]}"#,
    );
    let b = rule(r#"{"id":"a","vendor":"v","when":[{"fact":"source","matches":"a"}]}"#);
    let set = compile(vec![a, b], &names()).unwrap();
    assert_eq!(set.slots(), 3);
    let ids: Vec<_> = set.rules().iter().map(|r| r.rule.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    assert!(matches!(
        set.rules()[0].when[0],
        Test::Fact {
            op: Op::MatchesBytes(_),
            ..
        }
    ));
}

#[test]
fn the_cheapest_conditions_are_asked_first() {
    let set = compile(
        vec![rule(
            r#"{"id":"x","means":"incomplete","when":[{"xpath":"count(css('p')) > 2"},{"any":[{"css":"main"},{"fact":"has_h1","is":true}]},{"fact":"shown_text","at_most":50},{"status":200}]}"#,
        )],
        &names(),
    )
    .unwrap();
    let ready = &set.rules()[0];
    assert!(ready.tree);
    let layers: Vec<u8> = ready.when.iter().map(layer).collect();
    assert_eq!(layers, [0, 1, 3, 4]);
    let Test::Any(inner) = &ready.when[2] else {
        panic!("{:?}", ready.when[2]);
    };
    assert!(matches!(inner[0], Test::Fact { .. }), "{inner:?}");
}

#[test]
fn checks_go_with_challenged_or_incomplete() {
    for means in ["challenged", "incomplete"] {
        let json = format!(
            r#"{{"id":"x","means":"{means}","check":"choose-market","when":[{{"status":200}}]}}"#
        );
        let set = compile(vec![rule(&json)], &names()).unwrap();
        assert_eq!(
            set.rules()[0].check.as_ref().map(|c| c.id.as_str()),
            Some("choose-market")
        );
    }
}

#[test]
fn a_challenged_rule_names_its_check_and_what_it_names_is_declared() {
    let unnamed = rule(r#"{"id":"x","means":"challenged","when":[{"status":200}]}"#);
    let e = compile(vec![unnamed.clone()], &names()).unwrap_err();
    assert_eq!(
        e.to_string(),
        "rule \"x\": a `challenged` rule names its `check`"
    );
    assert_eq!(
        check_rule(&unnamed),
        Err("a `challenged` rule names its `check`".into())
    );
    let challenged = rule(
        r#"{"id":"x","means":"challenged","check":"passes-by-itself","when":[{"status":200}]}"#,
    );
    let set = compile(vec![challenged.clone()], &names()).unwrap();
    assert_eq!(
        set.rules()[0].check.as_ref().map(|c| c.id.as_str()),
        Some("passes-by-itself")
    );
    let e = compile(vec![challenged], &Checks::new()).unwrap_err();
    assert_eq!(
        e.to_string(),
        "rule \"x\": check `passes-by-itself` is in no checks.yaml"
    );
}

/// conditions.yaml's patterns, each written as one string, and a condition that is none.
fn said() -> Conditions {
    [
        ("words", r#""(?i)\bslide to\b""#),
        ("heads", "css('h1')"),
        ("broken", r#""(a""#),
    ]
    .into_iter()
    .map(|(id, source)| (id.to_string(), source.to_string()))
    .collect()
}

#[test]
fn a_fact_names_a_pattern_of_conditions_yaml_compiled_as_its_xpath_reads_it() {
    let set = compile_reading(
        vec![rule(
            r#"{"id":"x","means":"blocked","when":[{"fact":"title","matches":"$words"},{"xpath":"matches(string(/html), $words)"}]}"#,
        )],
        &names(),
        &said(),
    )
    .unwrap();
    let Test::Fact {
        op: Op::Matches(words),
        ..
    } = &set.rules()[0].when[0]
    else {
        panic!("{:?}", set.rules()[0].when[0]);
    };
    // As `matches()` compiles it: `\b` of ASCII words, the same for the sign and the decision.
    assert!(words.as_str().contains(r"(?-u:\b)"), "{}", words.as_str());
    assert!(words.is_match("Please SLIDE TO verify"));
    assert!(!words.is_match("slide tower"));
}

#[test]
fn a_fact_naming_no_pattern_of_conditions_yaml_is_refused_with_its_rule() {
    for (when, says) in [
        (
            r#"{"fact":"title","matches":"$nope"}"#,
            r#"rule "x": $nope: no condition of conditions.yaml written as one string (a pattern)"#,
        ),
        (
            r#"{"fact":"title","matches":"$heads"}"#,
            r#"rule "x": $heads: no condition of conditions.yaml written as one string (a pattern)"#,
        ),
        (
            r#"{"not":{"fact":"top_headings","matches":"$broken"}}"#,
            r#"rule "x": $broken: pattern "(a""#,
        ),
        (
            r#"{"body":{"matches":"$nope"}}"#,
            r#"rule "x": $nope: no condition of conditions.yaml written as one string (a pattern)"#,
        ),
        (
            r#"{"final_url":{"matches":"$heads"}}"#,
            r#"rule "x": $heads: no condition of conditions.yaml written as one string (a pattern)"#,
        ),
        (
            r#"{"seen":{"list":"nobodys"}}"#,
            r#"rule "x": seen { list: nobodys }: no selector list of lists.yaml"#,
        ),
    ] {
        let json = format!(r#"{{"id":"x","means":"blocked","when":[{when}]}}"#);
        let e = compile_reading(vec![rule(&json)], &names(), &said())
            .unwrap_err()
            .to_string();
        assert!(e.starts_with(says), "{when}: {e}");
    }
}

/// A body and the fact `source` read bytes: the pattern of conditions.yaml they name is compiled
/// from the same string as a pattern of bytes.
#[test]
fn a_body_and_the_source_name_a_pattern_of_conditions_yaml_read_as_bytes() {
    let set = compile_reading(
        vec![rule(
            r#"{"id":"x","means":"blocked","when":[{"body":{"matches":"$words"}},{"fact":"source","matches":"$words"},{"xpath":"matches(string(/html), $words)"}]}"#,
        )],
        &names(),
        &said(),
    )
    .unwrap();
    let mut read = 0;
    for test in &set.rules()[0].when {
        let (Test::Body { pattern: words, .. }
        | Test::Fact {
            op: Op::MatchesBytes(words),
            ..
        }) = test
        else {
            continue;
        };
        assert!(words.as_str().contains(r"(?-u:\b)"), "{}", words.as_str());
        assert!(words.is_match(b"Please SLIDE TO verify"));
        assert!(!words.is_match(b"slide tower"));
        read += 1;
    }
    assert_eq!(read, 2);
}

/// An address's pattern and a `named` sign name conditions.yaml's patterns as a fact does.
#[test]
fn an_address_and_a_named_sign_name_a_pattern_of_conditions_yaml() {
    let set = compile_reading(
        vec![rule(
            r#"{"id":"x","means":"blocked","when":[{"final_url":{"matches":"$words"}},{"asked_url":{"matches":"$words"}},{"named":"$words","at_least":2},{"xpath":"matches(string(/html), $words)"}]}"#,
        )],
        &names(),
        &said(),
    )
    .unwrap();
    let mut read = 0;
    for test in &set.rules()[0].when {
        let words = match test {
            Test::FinalUrl(words) | Test::AskedUrl(words) => words,
            Test::Named { index, .. } => &set.named()[*index],
            _ => continue,
        };
        assert!(words.as_str().contains(r"(?-u:\b)"), "{}", words.as_str());
        assert!(words.is_match("Please SLIDE TO verify"));
        read += 1;
    }
    assert_eq!((read, set.named().len()), (3, 1));
}

/// A `seen` or an `empty` of a selector list counts by the list's selectors, as `list()` finds.
#[test]
fn a_seen_or_an_empty_sign_reads_a_selector_list() {
    let set = compile(
        vec![rule(
            r#"{"id":"x","means":"incomplete","when":[{"seen":{"list":"tab-panels"}},{"empty":{"list":"tab-panels"}},{"xpath":"list('tab-panels')"}]}"#,
        )],
        &names(),
    )
    .unwrap();
    assert_eq!(set.seen(), [("[role=tabpanel]".to_string(), false)]);
    assert_eq!(set.empty(), [("[role=tabpanel]".to_string(), None)]);
}
