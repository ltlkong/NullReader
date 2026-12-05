use super::*;

fn conditions(items: &[(&str, &str)]) -> Conditions {
    items
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn conditions_are_put_in_their_places() {
    let c = conditions(&[
        ("main-content", "css('main, [role=main]')"),
        (
            "main-content-length",
            "shown-length($main-content, css('svg'))",
        ),
        ("words", "'a $b c'"),
        ("loop", "$loop or 1"),
    ]);
    assert_eq!(
        expand("$main-content-length <= 50 and $status = 200", &c).unwrap(),
        "(shown-length((css('main, [role=main]')), css('svg'))) <= 50 and $status = 200"
    );
    assert_eq!(
        expand("matches(., $words) and '$main-content'", &c).unwrap(),
        "matches(., ('a $b c')) and '$main-content'"
    );
    assert!(expand("$loop", &c).unwrap_err().contains("reads itself"));
}

#[test]
fn what_an_expression_names() {
    let n = named(
        "css('a, b')[matches(@href, ('^x(y)'), \"i\")] and $status > 3 and not(count(css(concat('a','b'))) > 1) and $status",
    )
    .unwrap();
    assert_eq!(n.variables, ["status"]);
    let calls: Vec<(&str, &[Option<String>])> = n
        .calls
        .iter()
        .map(|c| (c.name.as_str(), c.arguments.as_slice()))
        .collect();
    assert_eq!(
        calls,
        [
            ("css", &[Some("a, b".to_string())][..]),
            (
                "matches",
                &[None, Some("^x(y)".to_string()), Some("i".to_string())][..]
            ),
            (
                "concat",
                &[Some("a".to_string()), Some("b".to_string())][..]
            ),
            ("css", &[None][..]),
            ("count", &[None][..]),
            ("not", &[None][..]),
        ]
    );
}

#[test]
fn operators_and_node_tests_are_no_calls() {
    let n = named("a and (b or text()) and loaders()[1] div (2)").unwrap();
    let names: Vec<&str> = n.calls.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["loaders"]);
    assert_eq!(n.calls[0].arguments, []);
    assert!(named("css('a'").unwrap_err().contains("left open"));
    assert!(named("'open").unwrap_err().contains("left open"));
}
