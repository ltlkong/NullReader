//! The tree layer: rules that read the parsed document by CSS and by XPath, asked only when the
//! cheaper layers cannot decide, and judged the same by stand-ins for the packages behind the
//! judge's interfaces.

use std::sync::atomic::Ordering;

use super::plain;
use crate::judge::judges::{judge_with_rules_by, judged, layered};
use nr_scraper::judge::Judge;
use nr_scraper::judge::tree::Packages;
use nr_shared::model::Means;

/// Rules that select by CSS and by XPath, each behind a cheap condition.
const RULES: &str = r#"
- id: list-empty
  means: incomplete
  when:
    - { fact: shown_text, at_most: 60 }
    - { css: 'ul.results' }
    - { css: 'ul.results li', is: 0 }
- id: retry-shown
  means: error
  when:
    - { fact: shown_text, at_most: 60 }
    - xpath: "matches(squeeze(shown-text(css('button.retry'))), '^try\\s+again$', 'i')"
- id: note-missing
  means: blocked
  when:
    - { fact: title, matches: '^Notes$' }
    - xpath: "not(css('div.app p.note'))"
"#;

const FILLED: &str = "<html><head><title>Results</title></head><body><ul class=\"results\"><li>One</li><li>Two</li></ul></body></html>";
const EMPTY: &str =
    "<html><head><title>Results</title></head><body><ul class=\"results\"></ul></body></html>";
const RETRY: &str = "<html><head><title>Results</title></head><body><ul class=\"results\"></ul><button class=\"retry\">Try\n   again</button></body></html>";
const HIDDEN_RETRY: &str = "<html><head><title>Results</title></head><body><div hidden><button class=\"retry\">Try again</button></div><p>ok</p></body></html>";
const NOTES: &str = "<html><head><title>Notes</title></head><body><div class=\"app\"><p class=\"note\">kept</p></div></body></html>";
const NO_NOTES: &str = "<html><head><title>Notes</title></head><body><div class=\"app\"><p>none</p></div></body></html>";

async fn rule_of(judge: &Judge, html: &str) -> Option<(Means, String)> {
    judged(judge, 200, html).await.map(|j| (j.means, j.rule))
}

/// The same rule tests, by whatever packages the tree layer works by.
async fn the_tree_rules_judge(packages: Packages) {
    let judge = judge_with_rules_by(RULES, packages);
    let is = |means: Means, rule: &str| Some((means, rule.to_string()));
    assert_eq!(rule_of(&judge, FILLED).await, None);
    assert_eq!(
        rule_of(&judge, EMPTY).await,
        is(Means::Incomplete, "list-empty"),
        "a CSS rule"
    );
    assert_eq!(
        rule_of(&judge, RETRY).await,
        is(Means::Error, "retry-shown"),
        "an XPath rule with css() and matches(), which outranks the CSS rule"
    );
    assert_eq!(
        rule_of(&judge, HIDDEN_RETRY).await,
        None,
        "what the markup hides is not shown"
    );
    assert_eq!(rule_of(&judge, NOTES).await, None);
    assert_eq!(
        rule_of(&judge, NO_NOTES).await,
        is(Means::Blocked, "note-missing")
    );
}

#[tokio::test]
async fn css_and_xpath_rules_judge_by_the_packages() {
    the_tree_rules_judge(nr_scraper::judge::tree::packages()).await;
}

/// The judge names its packages nowhere but behind its interfaces.
#[tokio::test]
async fn css_and_xpath_rules_judge_the_same_by_stand_ins() {
    let (packages, parsed) = plain::packages();
    the_tree_rules_judge(packages).await;
    assert!(parsed.load(Ordering::SeqCst) > 0, "the stand-in parsed");
}

#[tokio::test]
async fn a_document_is_parsed_only_when_the_cheaper_layers_cannot_decide() {
    const LAYERED: &str = r"
- id: status-refused
  means: refused
  when: [{ status: 403 }]
- id: list-empty
  means: incomplete
  when:
    - { fact: shown_text, at_most: 60 }
    - { css: 'ul.results li', is: 0 }
";
    let (packages, parsed) = plain::counted();
    let judge = judge_with_rules_by(LAYERED, packages);
    let parses = || parsed.swap(0, Ordering::SeqCst);

    // A page of content: the fact fails the rule, nothing reads the tree.
    let long = format!("<html><body><p>{}</p></body></html>", "word ".repeat(40));
    assert_eq!(judged(&judge, 200, &long).await, None);
    assert_eq!(parses(), 0, "a whole page the facts decide");

    // A stronger rule the reply decides: the weaker tree rule is not asked.
    let refused = judged(&judge, 403, EMPTY).await.unwrap();
    assert_eq!(refused.rule, "status-refused");
    assert_eq!(parses(), 0, "a rule that could not decide is not asked");

    // The facts leave the tree rule open: the document is parsed, once.
    let empty = judged(&judge, 200, EMPTY).await.unwrap();
    assert_eq!(empty.rule, "list-empty");
    assert_eq!(parses(), 1);
    assert_eq!(judged(&judge, 200, FILLED).await, None);
    assert_eq!(parses(), 1, "open by the facts, failed by the tree");
}

/// A body that is no HTML has no document to parse: a rule that reads one does not hold of it.
#[tokio::test]
async fn a_tree_rule_holds_only_of_an_html_document() {
    let (packages, parsed) = plain::counted();
    let judge = judge_with_rules_by(
        "- { id: no-heading, means: incomplete, when: [{ xpath: \"not(css('h1'))\" }] }",
        packages,
    );
    let mut inspector = judge.inspector(None, &http::HeaderMap::new());
    let mut judging = judge.reply(
        nr_scraper::judge::Reply {
            status: 200,
            headers: &http::HeaderMap::new(),
            asked_url: "https://shop.example/data.json",
            final_url: "https://shop.example/data.json",
        },
        &inspector,
    );
    let body = bytes::Bytes::from_static(b"{\"a\":1}");
    inspector.feed(&body);
    inspector.end();
    assert_eq!(judging.conclude(&mut inspector, &[body]).await, Ok(None));
    assert_eq!(parsed.load(Ordering::SeqCst), 0);
    assert!(judged(&judge, 200, "<p>x</p>").await.is_some());
}

/// XPath as the rules write it.
#[tokio::test]
async fn xpath_reads_conditions_variables_and_the_judges_measures() {
    let judge = layered(&[
        (
            "conditions.yaml",
            r#"
- id: test-main
  xpath: "css('main, [role=main]')"
- id: test-main-length
  xpath: "shown-length($test-main, css('svg'))"
- id: test-loading-words
  xpath: "'^(?:loading|please wait)\\W*$'"
"#,
        ),
        (
            "rules.yaml",
            r#"
- id: test-main-says-loading
  means: blocked
  when:
    - xpath: "$status = 200 and $test-main and $test-main-length <= 50"
    - xpath: "matches(shown-text($test-main, css('svg')), $test-loading-words, 'i') and not(drawn($test-main))"
- id: test-tab-empty
  means: blocked
  when:
    - xpath: >-
        css('[role=tab][aria-selected=true]')[not(ancestor::nav)]/@aria-controls
        = css('[role=tabpanel]')[not(matches(., '\S'))]/@id
- id: test-loaders
  means: blocked
  when:
    - xpath: "count(loaders()[not(self::svg)]) >= 2 and word-count(shown-text(/html/body)) < 4"
"#,
        ),
    ]);
    let rule = |html: &'static str| {
        let judge = judge.clone();
        async move { judged(&judge, 200, html).await.map(|j| j.rule) }
    };
    assert_eq!(
        rule("<body><main><svg><title>icon</title></svg> Loading… </main></body>").await,
        Some("test-main-says-loading".to_string())
    );
    assert_ne!(
        rule("<body><main>Loading… <img src=a.png></main></body>").await,
        Some("test-main-says-loading".to_string()),
        "something is drawn in it"
    );
    assert_eq!(
        rule(
            "<body><div role=tab aria-selected=true aria-controls=p1>One</div>\
             <div role=tabpanel id=p1> </div><div role=tabpanel id=p2>two</div></body>"
        )
        .await,
        Some("test-tab-empty".to_string())
    );
    assert_eq!(
        rule(
            "<body><nav><div role=tab aria-selected=true aria-controls=p1>One</div></nav>\
             <div role=tabpanel id=p1> </div></body>"
        )
        .await
        .filter(|rule| rule.starts_with("test-")),
        None
    );
    assert_eq!(
        rule(
            "<body><div class=\"card skeleton\"></div><div aria-busy=true></div>\
             <button class=spinner>go</button><template><i class=loader></i></template></body>"
        )
        .await,
        Some("test-loaders".to_string()),
        "two loaders: a control and a kept template's are none"
    );
}

/// A long document is parsed off the caller's task, and judged the same.
#[tokio::test(start_paused = true)]
async fn a_long_document_is_judged_the_same() {
    let judge = judge_with_rules_by(RULES, nr_scraper::judge::tree::packages());
    let padding = format!("<!-- {} -->", "x".repeat(200 << 10));
    let started = tokio::time::Instant::now();
    let long = EMPTY.replace("<body>", &format!("<body>{padding}"));
    let judgement = judged(&judge, 200, &long).await.unwrap();
    assert_eq!(judgement.rule, "list-empty");
    assert_eq!(started.elapsed(), std::time::Duration::ZERO);
}
