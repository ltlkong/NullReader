use super::*;

fn list(yaml: &str) -> List {
    serde_saphyr::from_str(yaml).unwrap()
}

#[test]
fn words_are_found_in_any_ascii_case_and_patterns_as_written() {
    let words = text_pattern(&list("{ id: a, words: [captcha, 'a.b'] }")).unwrap();
    assert!(words.is_match("g-reCAPTCHA-response") && words.is_match("xa.by"));
    assert!(!words.is_match("axb"), "a word is no pattern");
    let patterns = text_pattern(&list("{ id: a, patterns: ['human$', '^sorry$'] }")).unwrap();
    assert!(patterns.is_match("areyouhuman") && patterns.is_match("sorry"));
    assert!(!patterns.is_match("humans") && !patterns.is_match("sorryx"));
}

#[test]
fn a_list_is_read_as_it_is_written_or_refused() {
    let err = |yaml: &str| Lists::compile(&[list(yaml)]).unwrap_err();
    assert_eq!(
        err("{ id: nobodys, words: [a] }"),
        "list `nobodys`: no part of the judge reads it"
    );
    assert_eq!(
        err("{ id: hiding-markup, words: [a] }"),
        "list `hiding-markup`: is read as selectors"
    );
    assert_eq!(
        err("{ id: error-names, words: [a], patterns: [b] }"),
        "list `error-names`: lists one of words, patterns, selectors or names, at least one"
    );
    assert_eq!(
        err("{ id: error-names, names: { nl: [Nederlands] } }"),
        "list `error-names`: is read as words or patterns"
    );
    assert_eq!(
        err("{ id: error-names, selectors: [a] }"),
        "list `error-names`: is read as words or patterns"
    );
    // A selector list of another id is the rules' own: taken, the set goes on to the lists it
    // lacks.
    let e = err("{ id: rules-own, selectors: [a] }");
    assert!(
        e.ends_with("is in no lists.yaml") && !e.contains("rules-own"),
        "{e}"
    );
    assert_eq!(
        err("{ id: language-names, words: [Nederlands] }"),
        "list `language-names`: is read as names"
    );
    assert_eq!(
        err("{ id: language-names, names: { xx: [Xish] } }"),
        "list `language-names`: `xx` is no ISO 639-1 language code"
    );
    for selector in ["a > > b", "body > [hidden]", ".hidden"] {
        let e = err(&format!(
            "{{ id: hiding-markup, selectors: ['{selector}'] }}"
        ));
        assert!(
            e.starts_with(&format!("list `hiding-markup`: selectors {selector:?}: ")),
            "{e}"
        );
    }
    assert_eq!(
        err("{ id: hiding-markup, selectors: ['[hidden]'] }"),
        "list `unshown-content` is in no lists.yaml"
    );
}
