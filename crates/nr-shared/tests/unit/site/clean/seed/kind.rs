//! The URL cleaning rules as seed data.

use crate::site::base_rules;
use crate::site::{Refused, UrlCleaner};
use std::collections::BTreeMap;
use url::Url;

use super::*;

fn set(name: &str, providers: &str) -> NamedSet {
    NamedSet {
        name: name.into(),
        files: [(
            DOCUMENT.to_string(),
            format!(r#"{{"providers": {{{providers}}}}}"#),
        )]
        .into(),
    }
}

fn clean(rules: &impl UrlCleaner, address: &str) -> Result<String, Refused> {
    rules.clean(&Url::parse(address).unwrap()).map(String::from)
}

#[test]
fn the_sets_merge_in_their_order() {
    let merged = UrlCleanSeed::merge(&[
        set(
            "base",
            r#""b": {"urlPattern": ".*", "rules": ["x"]}, "a": {"urlPattern": ".*"}"#,
        ),
        set(
            "closed",
            r#""c": {"urlPattern": "^https://example\\.com/\\?y=1$", "rules": ["y"]}"#,
        ),
    ])
    .unwrap();
    let names: Vec<&str> = merged.providers.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["b", "a", "c"]);
    let rules = UrlCleanSeed::compile(merged).unwrap();
    assert_eq!(
        clean(&rules, "https://example.com/?y=1&x=2"),
        Ok("https://example.com/".into()),
        "the later set's provider applies to what the earlier one's left"
    );
}

#[test]
fn two_sets_naming_one_provider_are_refused() {
    let error = UrlCleanSeed::merge(&[
        set("base", r#""globalRules": {"urlPattern": ".*"}"#),
        set(
            "closed",
            r#""other": {"urlPattern": ".*"}, "globalRules": {"urlPattern": ".*"}"#,
        ),
    ])
    .unwrap_err();
    assert_eq!(
        error,
        "closed/rules.json: provider \"globalRules\" is named again: set base names it"
    );
}

#[test]
fn a_set_whose_pattern_does_not_compile_is_refused_saying_where() {
    let merged = UrlCleanSeed::merge(&[
        set("base", r#""a": {"urlPattern": ".*"}"#),
        set("closed", r#""b": {"urlPattern": ".*", "rules": ["(x"]}"#),
    ])
    .unwrap();
    let error = UrlCleanSeed::compile(merged).unwrap_err();
    assert!(
        error.starts_with("closed/rules.json: provider \"b\": rules[0] \"(x\": "),
        "{error}"
    );
}

#[test]
fn a_set_is_its_one_file_of_rules() {
    let empty = NamedSet {
        name: "base".into(),
        files: BTreeMap::default(),
    };
    let error = UrlCleanSeed::merge(&[empty]).unwrap_err();
    assert!(error.starts_with("base: holds no rules.json"), "{error}");
    let error = UrlCleanSeed::merge(&[NamedSet {
        name: "base".into(),
        files: [(DOCUMENT.to_string(), "[]".to_string())].into(),
    }])
    .unwrap_err();
    assert!(error.starts_with("base/rules.json: "), "{error}");
}

/// The base set takes out what it lists, and only that.
#[test]
fn the_base_set_takes_out_the_tracking_parameters() {
    let rules = base_rules();
    assert_eq!(
        clean(
            &rules,
            "https://example.com/a?utm_source=x&id=1&UTM_Campaign=y&fbclid=f&gclid=g&_ga=1&page=2"
        ),
        Ok("https://example.com/a?id=1&page=2".into())
    );
    assert_eq!(
        clean(&rules, "https://example.com/a?utm=1&ref=2"),
        Ok("https://example.com/a?utm=1&ref=2".into())
    );
}
