use super::*;

fn condition(json: &str) -> Result<Condition, String> {
    serde_json::from_str(json).map_err(|e| e.to_string())
}

#[test]
fn reads_each_kind_and_writes_it_back_the_same() {
    for json in [
        r#"{"status":403}"#,
        r#"{"status":[500,599]}"#,
        r#"{"header":{"name":"cf-ray"}}"#,
        r#"{"header":{"name":"cf-mitigated","is":"challenge"}}"#,
        r#"{"header":{"name":"x-px-blocked","not":"0"}}"#,
        r#"{"cookie":{"is":"__cf_bm"}}"#,
        r#"{"cookie":{"starts":"incap_ses_"}}"#,
        r#"{"document":"sent"}"#,
        r#"{"live":true}"#,
        r#"{"runs":"renderer"}"#,
        r#"{"fact":"prose_paragraphs","at_most":1999}"#,
        r#"{"url":"sent-home"}"#,
        r#"{"final_url":{"matches":"x"}}"#,
        r#"{"final_url":{"matches":"$chooser-address"}}"#,
        r#"{"asked_url":{"matches":"x"}}"#,
        r#"{"fact":"shown_text","at_most":2000}"#,
        r#"{"fact":"main_shown_text","at_most":25,"percent_of":"shown_text"}"#,
        r#"{"fact":"has_h1","is":false}"#,
        r#"{"fact":"top_headings","matches":"$rate-limit-words"}"#,
        r#"{"fact":"scripts","is":0}"#,
        r#"{"fact":"ids","has":"challenge-form"}"#,
        r#"{"seen":"main, [role=main]"}"#,
        r#"{"seen":"template","at_least":2}"#,
        r#"{"seen":"[role=tab]","unframed":true}"#,
        r#"{"empty":"[role=tabpanel]"}"#,
        r#"{"empty":"ul, ol","holding":"template"}"#,
        r#"{"empty":{"list":"tab-panels"}}"#,
        r#"{"named":"(?i)skeleton","at_least":5}"#,
        r#"{"named":"$loader-names","at_least":5}"#,
        r#"{"body":{"matches":"(?i)try again"}}"#,
        r#"{"css":"main, [role=main]"}"#,
        r#"{"css":"li.card","at_least":3}"#,
        r#"{"css":"h1","is":0}"#,
        r#"{"xpath":"count(css('p')) > 2"}"#,
        r#"{"any":[{"status":1},{"not":{"all":[{"status":2}]}}]}"#,
    ] {
        let c = condition(json).unwrap();
        assert_eq!(serde_json::to_string(&c).unwrap(), json);
    }
    assert_eq!(
        condition(r#"{"fact":"scripts","is":0}"#).unwrap(),
        Condition::Fact {
            fact: Fact::Scripts,
            test: FactTest::Is(Literal::Number(0))
        }
    );
    assert_eq!(
        condition(r#"{"fact":"title","matches":"$rate-limit-words"}"#).unwrap(),
        Condition::Fact {
            fact: Fact::Title,
            test: FactTest::Matches(Pattern::Condition("rate-limit-words".into()))
        }
    );
}

#[test]
fn is_strict() {
    for (json, says) in [
        (r#"{"statu":403}"#, "unknown field `statu`"),
        (r#"{"status":403,"header":{"name":"a"}}"#, "only one of"),
        (r"{}", "names one of"),
        (r#"{"fact":"nope","is":1}"#, "unknown variant `nope`"),
        (r#"{"fact":"title"}"#, "exactly one of"),
        (
            r#"{"fact":"title","matches":"a","has":"b"}"#,
            "exactly one of",
        ),
        (r#"{"status":403,"is":1}"#, "go with `fact`"),
        (
            r#"{"status":403,"percent_of":"shown_text"}"#,
            "go with `fact`",
        ),
        (
            r#"{"fact":"scripts","is":1,"percent_of":"shown_text"}"#,
            "percent_of goes with",
        ),
        (r#"{"css":"a","matches":"x"}"#, "take at most one"),
        (r#"{"css":"a","is":true}"#, "count elements"),
        (r#"{"css":"a","seen":"b"}"#, "only one of"),
        (r#"{"named":"a","seen":"b"}"#, "only one of"),
        (r#"{"named":"a","has":"b"}"#, "take at most one"),
        (r#"{"named":"a","unframed":true}"#, "unframed goes with"),
        (r#"{"status":200,"holding":"a"}"#, "go with `fact`"),
        (r#"{"css":"a","xpath":"b"}"#, "only one of"),
        (r#"{"status":[599,500]}"#, "goes down"),
        (r#"{"header":{"name":"a","is":"b","not":"c"}}"#, "both"),
        (
            r#"{"header":{"name":"a","value":"b"}}"#,
            "unknown field `value`",
        ),
        (r#"{"cookie":{}}"#, "exactly one"),
        (r#"{"any":[]}"#, "lists nothing"),
    ] {
        let err = condition(json).unwrap_err();
        assert!(err.contains(says), "{json}: {err}");
    }
}

#[test]
fn a_rule_is_of_the_document_unless_it_says_own_request() {
    let json = r#"{"id":"a","means":"blocked","when":[{"status":403}]}"#;
    let rule: Rule = serde_json::from_str(json).unwrap();
    assert_eq!(rule.of, Of::Document);
    assert_eq!(serde_json::to_string(&rule).unwrap(), json);
    let json = r#"{"id":"a","means":"blocked","of":"own-request","when":[{"status":403}]}"#;
    let rule: Rule = serde_json::from_str(json).unwrap();
    assert_eq!(rule.of, Of::OwnRequest);
    assert_eq!(serde_json::to_string(&rule).unwrap(), json);
    let err = serde_json::from_str::<Rule>(
        r#"{"id":"a","means":"blocked","of":"frame","when":[{"status":403}]}"#,
    )
    .unwrap_err()
    .to_string();
    assert!(err.contains("unknown variant `frame`"), "{err}");
}

#[test]
fn a_rule_is_strict_too() {
    let err = serde_json::from_str::<Rule>(r#"{"id":"a","means":"blocked","when":[],"why":1}"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown field `why`"), "{err}");
    let err = serde_json::from_str::<Rule>(r#"{"id":"a","means":"stopped","when":[]}"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown means `stopped`"), "{err}");
}

/// The seed writes what a page is in kebab case, where the services write snake case.
#[test]
fn a_rule_writes_what_a_page_is_in_the_seeds_kebab_case() {
    let json = r#"{"id":"a","means":"rate-limited","when":[{"status":429}]}"#;
    let rule: Rule = serde_json::from_str(json).unwrap();
    assert_eq!(rule.means, Some(Means::RateLimited));
    assert_eq!(serde_json::to_string(&rule).unwrap(), json);
    let err = serde_json::from_str::<Rule>(r#"{"id":"a","means":"rate_limited","when":[]}"#)
        .unwrap_err()
        .to_string();
    assert!(err.contains("unknown means `rate_limited`"), "{err}");
}
