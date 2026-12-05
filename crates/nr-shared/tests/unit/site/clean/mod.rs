//! The rules read from their format and applied.

use url::Url;

use super::*;

/// The rules a file of `providers` (its `"providers"` object's entries) writes, compiled.
fn rules(providers: &str) -> Result<UrlRules, String> {
    UrlRules::compile(&rules::read(&format!(
        r#"{{"providers": {{{providers}}}}}"#
    ))?)
}

/// `address` cleaned by `rules`.
fn clean(rules: &UrlRules, address: &str) -> Result<String, Refused> {
    rules.clean(&Url::parse(address).unwrap()).map(String::from)
}

#[test]
fn a_rule_removes_the_parameters_its_whole_name_matches() {
    let rules = rules(r#""p": {"urlPattern": ".*", "rules": ["utm_.*", "ref"]}"#).unwrap();
    assert_eq!(
        clean(
            &rules,
            "https://example.com/a?utm_source=x&id=7&ref=y&UTM_Medium=z&referrer=q"
        ),
        Ok("https://example.com/a?id=7&referrer=q".into()),
        "the whole name, without regard to case"
    );
    assert_eq!(
        clean(&rules, "https://example.com/a?ref=1&utm_x=2"),
        Ok("https://example.com/a".into()),
        "a query left empty goes"
    );
    assert_eq!(
        clean(&rules, "https://example.com/a?id=1&&ref&id=2"),
        Ok("https://example.com/a?id=1&&id=2".into()),
        "a name without a value is a name; what else is there stays as it was"
    );
    assert_eq!(
        clean(&rules, "https://example.com/a?utm%5Fsource=1&id=2"),
        Ok("https://example.com/a?id=2".into()),
        "a name is matched decoded too"
    );
    assert_eq!(
        clean(&rules, "https://example.com/a?id=2"),
        Ok("https://example.com/a?id=2".into())
    );
}

#[test]
fn a_rule_removes_the_parameters_of_the_fragment_too() {
    let rules = rules(r#""p": {"urlPattern": ".*", "rules": ["utm_.*"]}"#).unwrap();
    assert_eq!(
        clean(&rules, "https://example.com/a?id=1#utm_source=x&section=2"),
        Ok("https://example.com/a?id=1#section=2".into())
    );
    assert_eq!(
        clean(&rules, "https://example.com/a#utm_source=x"),
        Ok("https://example.com/a".into())
    );
    assert_eq!(
        clean(&rules, "https://example.com/a#top"),
        Ok("https://example.com/a#top".into())
    );
}

#[test]
fn referral_marketing_is_removed_as_rules_are() {
    let rules = rules(
        r#""shop": {"urlPattern": "^https://shop\\.example/", "referralMarketing": ["tag"]}"#,
    )
    .unwrap();
    assert_eq!(
        clean(&rules, "https://shop.example/item?tag=me-20&size=4"),
        Ok("https://shop.example/item?size=4".into())
    );
}

#[test]
fn a_raw_rule_removes_what_it_matches_in_the_address() {
    let rules =
        rules(r#""shop": {"urlPattern": "^https://shop\\.example/", "rawRules": ["/ref=[^/?]*"]}"#)
            .unwrap();
    assert_eq!(
        clean(&rules, "https://shop.example/item/ref=sr_1_1?size=4"),
        Ok("https://shop.example/item?size=4".into())
    );
}

#[test]
fn what_a_raw_rule_leaves_must_be_an_address() {
    let rules = rules(r#""p": {"urlPattern": ".*", "rawRules": ["^https://"]}"#).unwrap();
    assert!(matches!(
        clean(&rules, "https://example.com/a"),
        Err(Refused::RawRule { provider, left, .. }) if provider == "p" && left == "example.com/a"
    ));
}

#[test]
fn a_provider_applies_only_to_its_addresses() {
    let rules =
        rules(r#""shop": {"urlPattern": "^https?://(?:www\\.)?shop\\.example/", "rules": ["id"]}"#)
            .unwrap();
    assert_eq!(
        clean(&rules, "https://WWW.Shop.example/a?id=1"),
        Ok("https://www.shop.example/a".into())
    );
    assert_eq!(
        clean(&rules, "https://other.example/a?id=1"),
        Ok("https://other.example/a?id=1".into())
    );
}

#[test]
fn an_exception_keeps_the_address_from_its_provider() {
    let rules = rules(
        r#""p": {"urlPattern": ".*", "rules": ["ref"], "exceptions": ["^https://example\\.com/login"]},
           "q": {"urlPattern": ".*", "rules": ["utm_.*"]}"#,
    )
    .unwrap();
    assert_eq!(
        clean(&rules, "https://example.com/login?ref=1&utm_source=2"),
        Ok("https://example.com/login?ref=1".into()),
        "the other providers still apply"
    );
    assert_eq!(
        clean(&rules, "https://example.com/a?ref=1"),
        Ok("https://example.com/a".into())
    );
}

#[test]
fn the_providers_apply_in_their_order_each_to_what_the_one_before_left() {
    // The second's pattern matches only once the first removed `x`.
    let then = rules(
        r#""first": {"urlPattern": ".*", "rules": ["x"]},
           "second": {"urlPattern": "^https://example\\.com/a\\?y=1$", "rules": ["y"]}"#,
    )
    .unwrap();
    assert_eq!(
        clean(&then, "https://example.com/a?y=1&x=2"),
        Ok("https://example.com/a".into())
    );
    // And a later provider no longer applies to what an earlier changed.
    let no_longer = rules(
        r#""first": {"urlPattern": ".*", "rules": ["x"]},
           "second": {"urlPattern": "x=", "completeProvider": true}"#,
    )
    .unwrap();
    assert_eq!(
        clean(&no_longer, "https://example.com/a?x=2"),
        Ok("https://example.com/a".into())
    );
}

#[test]
fn a_redirect_wrapper_gives_the_address_it_carries_cleaned() {
    let rules = rules(
        r#""tracking": {"urlPattern": ".*", "rules": ["utm_.*"]},
           "wrapper": {"urlPattern": "^https://out\\.example/", "redirections": ["^https://out\\.example/r\\?.*?u=([^&]*)"]}"#,
    )
    .unwrap();
    assert_eq!(
        clean(
            &rules,
            "https://out.example/r?s=1&u=https%3A%2F%2Fexample.com%2Fa%3Fid%3D1%26utm_source%3Dx&t=2"
        ),
        Ok("https://example.com/a?id=1".into()),
        "decoded, and cleaned from the first provider"
    );
    assert_eq!(
        clean(
            &rules,
            "https://out.example/r?u=https%253A%252F%252Fexample.com%252Fb"
        ),
        Ok("https://example.com/b".into()),
        "decoded until it is no more"
    );
    assert_eq!(
        clean(&rules, "https://out.example/about?id=1"),
        Ok("https://out.example/about?id=1".into()),
        "an address no redirection matches is the provider's like any other"
    );
}

#[test]
fn a_redirect_wrapper_must_carry_an_http_address() {
    let rules = rules(
        r#""wrapper": {"urlPattern": "^https://out\\.example/", "redirections": ["[?&]u=([^&]*)"]}"#,
    )
    .unwrap();
    for carried in ["example.com%2Fa", "javascript%3Aalert(1)", ""] {
        let address = format!("https://out.example/r?u={carried}");
        assert!(
            matches!(
                clean(&rules, &address),
                Err(Refused::Redirection { ref provider, .. }) if provider == "wrapper"
            ),
            "{address}"
        );
    }
}

#[test]
fn wrappers_unwrapped_in_turn_until_one_carries_no_other() {
    let rules = rules(
        r#""a": {"urlPattern": "^https://a\\.example/", "redirections": ["[?&]to=([^&]*)"]},
           "b": {"urlPattern": "^https://b\\.example/", "redirections": ["[?&]to=([^&]*)"]}"#,
    )
    .unwrap();
    assert_eq!(
        clean(
            &rules,
            "https://a.example/?to=https%3A%2F%2Fb.example%2F%3Fto%3Dhttps%253A%252F%252Fexample.com%252Fa"
        ),
        Ok("https://example.com/a".into())
    );
}

#[test]
fn a_wrapper_that_carries_itself_is_refused() {
    let rules = rules(
        r#""a": {"urlPattern": "^https://a\\.example/", "redirections": ["^(https://a\\.example/.*)$"]}"#,
    )
    .unwrap();
    assert!(matches!(
        clean(&rules, "https://a.example/?to=x"),
        Err(Refused::Redirection { ref why, .. }) if why.contains("go round")
    ));
}

#[test]
fn a_complete_provider_refuses_the_address_naming_itself() {
    let rules = rules(
        r#""tracker": {"urlPattern": "^https://tracker\\.example/", "completeProvider": true,
                        "exceptions": ["^https://tracker\\.example/privacy"]}"#,
    )
    .unwrap();
    let refused = clean(&rules, "https://tracker.example/c?id=1");
    assert_eq!(
        refused,
        Err(Refused::Complete {
            provider: "tracker".into()
        })
    );
    assert!(refused.unwrap_err().to_string().contains("\"tracker\""));
    assert_eq!(
        clean(&rules, "https://tracker.example/privacy"),
        Ok("https://tracker.example/privacy".into()),
        "but an exception"
    );
}

#[test]
fn a_complete_provider_unwraps_before_it_refuses() {
    let rules = rules(
        r#""clicks": {"urlPattern": "^https://clicks\\.example/", "completeProvider": true,
                       "redirections": ["[?&]dest=([^&]*)"]}"#,
    )
    .unwrap();
    assert_eq!(
        clean(
            &rules,
            "https://clicks.example/c?dest=https%3A%2F%2Fexample.com%2F"
        ),
        Ok("https://example.com/".into())
    );
    assert!(clean(&rules, "https://clicks.example/c?id=1").is_err());
}

#[test]
fn a_pattern_that_does_not_compile_refuses_the_rules_naming_it() {
    for (provider, field) in [
        (r#""p": {"urlPattern": "(unclosed"}"#, "urlPattern"),
        (
            r#""p": {"urlPattern": ".*", "rules": ["ok", "[z-a]"]}"#,
            "rules[1]",
        ),
        (
            r#""p": {"urlPattern": ".*", "rawRules": ["(?<x"]}"#,
            "rawRules[0]",
        ),
        (
            r#""p": {"urlPattern": ".*", "referralMarketing": ["*"]}"#,
            "referralMarketing[0]",
        ),
        (
            r#""p": {"urlPattern": ".*", "exceptions": ["\\"]}"#,
            "exceptions[0]",
        ),
        (
            r#""p": {"urlPattern": ".*", "redirections": ["(?=x)(.*)"]}"#,
            "redirections[0]",
        ),
    ] {
        let error = rules(provider)
            .err()
            .unwrap_or_else(|| panic!("{provider} compiled"));
        assert!(error.starts_with("provider \"p\": "), "{error}");
        assert!(error.contains(field), "{field}: {error}");
    }
}

#[test]
fn a_redirection_without_a_group_is_refused() {
    let error = rules(r#""p": {"urlPattern": ".*", "redirections": ["[?&]u=[^&]*"]}"#)
        .err()
        .unwrap();
    assert!(
        error.contains("redirections[0]") && error.contains("no group"),
        "{error}"
    );
}

#[test]
fn the_format_is_read_strictly_and_in_order() {
    let read = rules::read(
        r#"{"providers": {"b": {"urlPattern": "b", "forceRedirection": true}, "a": {"urlPattern": "a"}}}"#,
    )
    .unwrap();
    let names: Vec<&str> = read.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["b", "a"]);
    let error =
        rules::read(r#"{"providers": {"a": {"urlPattern": "a"}, "a": {"urlPattern": "b"}}}"#)
            .unwrap_err();
    assert!(error.contains("\"a\" is written twice"), "{error}");
    let error =
        rules::read(r#"{"providers": {"a": {"urlPattern": "a", "rule": ["x"]}}}"#).unwrap_err();
    assert!(error.contains("rule"), "{error}");
    assert!(
        rules::read(r#"{"providers": {"a": {"rules": ["x"]}}}"#).is_err(),
        "urlPattern is asked"
    );
}
