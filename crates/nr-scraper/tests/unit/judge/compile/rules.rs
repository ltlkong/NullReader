use super::*;

/// The rules compiled, their tree conditions by a page set of the test's own.
fn compile(rules: Vec<Rule>, checks: &Checks) -> Result<RuleSet, RuleError> {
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
        ("hiding-markup", "[hidden]".to_string()),
        ("drawn-content", "img".to_string()),
        ("declared-loaders", "progress".to_string()),
        ("page-frame", "header".to_string()),
    ]
    .into();
    let mut pages = PageSet::new(crate::judge::tree::packages(), lists, &probe).unwrap();
    RuleSet::compile(rules, checks, &mut pages, &Conditions::new())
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
    assert!(ready.tree && set.reads_tree());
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
