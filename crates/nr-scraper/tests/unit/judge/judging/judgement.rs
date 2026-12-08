use std::sync::Arc;

use bytes::Bytes;
use http::{HeaderMap, HeaderValue};
use nr_shared::model::Means;

use super::sample::{judge, new, seed};
use super::*;
use crate::judge::compile::Compiled;
use crate::judge::facts::{Frames, Measurements};
use crate::judge::judging::hold;
use crate::judge::seed::DocumentKind;

fn rules(yaml: &str) -> Arc<Compiled> {
    Arc::new(crate::judge::judges::with_rules(yaml))
}

fn whole(rules: &Arc<Compiled>, status: u16, headers: &HeaderMap, html: &str) -> Option<Judgement> {
    let mut inspector = new(rules);
    let document = Bytes::copy_from_slice(html.as_bytes());
    inspector.feed(&document);
    inspector.end();
    crate::judge::judges::wait(judge(rules, status, headers).conclude(&mut inspector, &[document]))
        .expect("the page is judged")
}

const RULES: &str = r"
- id: a-site-blocked
  means: blocked
  when: [{ fact: title, matches: '(?i)denied' }]
- id: b-site-challenge
  means: challenged
  check: passes-by-itself
  when: [{ fact: title, matches: '(?i)denied' }]
- id: c-site-challenge
  means: challenged
  check: passes-by-itself
  when: [{ fact: title, matches: '(?i)denied' }]
- id: vendor-header
  vendor: acme
  when: [header: { name: x-acme }]
- id: vendor-rate-limited
  vendor: acme
  means: rate-limited
  when: [{ fact: source, matches: 'acme-slow' }]
";

#[test]
fn strongest_means_then_first_id() {
    let j = whole(
        &rules(RULES),
        200,
        &HeaderMap::new(),
        "<title>Access denied</title>",
    )
    .unwrap();
    assert_eq!(
        (j.means, j.rule.as_str()),
        (Means::Challenged, "b-site-challenge")
    );
    assert_eq!(j.vendor, None);
    assert_eq!(
        j.check.map(|c| (c.id.to_string(), c.passes)),
        Some((
            "passes-by-itself".into(),
            crate::judge::seed::Passes::Unattended
        ))
    );
}

#[test]
fn a_vendors_rule_decides_before_the_sites() {
    let j = whole(
        &rules(RULES),
        200,
        &HeaderMap::new(),
        "<title>Access denied</title><p>acme-slow</p>",
    )
    .unwrap();
    assert_eq!(
        (j.means, j.rule.as_str(), j.vendor.as_deref()),
        (Means::RateLimited, "vendor-rate-limited", Some("acme"))
    );
    assert_eq!(j.check, None);
}

#[test]
fn a_rule_naming_only_its_vendor_names_the_replys() {
    let mut headers = HeaderMap::new();
    headers.insert("x-acme", HeaderValue::from_static("1"));
    headers.insert("retry-after", HeaderValue::from_static("30"));
    let j = whole(&rules(RULES), 200, &headers, "<title>Access denied</title>").unwrap();
    assert_eq!(j.rule, "b-site-challenge");
    assert_eq!(j.vendor.as_deref(), Some("acme"));
    assert_eq!(j.retry_after_ms, Some(30_000));
    // Alone it decides nothing: the page is whole.
    assert_eq!(
        whole(&rules(RULES), 200, &headers, "<title>Hi</title>"),
        None
    );
}

#[test]
fn settles_as_soon_as_nothing_still_open_could_change_it() {
    let rules = rules(RULES);
    let headers = HeaderMap::new();
    let mut inspector = new(&rules);
    let mut judge = judge(&rules, 200, &headers);
    inspector.feed(b"<title>Access denied</title>");
    // The site's rules hold, but the vendor's (on `source`) is still open.
    assert_eq!(judge.look(&inspector), Ok(Look::Open));
    inspector.feed(&vec![b' '; crate::judge::facts::SOURCE_BYTES]);
    let Ok(Look::Settled(Some(j))) = judge.look(&inspector) else {
        panic!("settled once the source is read");
    };
    assert_eq!(j.rule, "b-site-challenge");
}

#[test]
fn a_forced_answer_is_not_kept() {
    let rules = rules("- id: t\n  means: blocked\n  when: [{ fact: title, matches: 'no' }]\n");
    let headers = HeaderMap::new();
    let mut inspector = new(&rules);
    let mut judge = judge(&rules, 200, &headers);
    let start = Bytes::from_static(b"<title>n");
    inspector.feed(&start);
    assert_eq!(
        crate::judge::judges::wait(judge.conclude(&mut inspector, &[start])),
        Ok(None)
    );
    inspector.feed(b"o</title>");
    assert!(
        matches!(judge.look(&inspector), Ok(Look::Settled(Some(ref j))) if j.rule == "t"),
        "the title read whole decides"
    );
}

/// A page is whole only once all of it is read, or all that is held.
#[test]
fn whole_is_known_at_the_end_of_what_is_held() {
    let rules = seed();
    let paragraph = format!(
        "<p>{}</p>\n",
        "Plenty of words about the subject. ".repeat(12)
    );
    let html = format!(
        "<!doctype html><html><head><title>A long read</title><script src=/app.js></script></head>\
         <body><nav>Home</nav><h1>A long read</h1>{}</body></html>",
        paragraph.repeat(1000)
    );
    let chunks = || {
        let chunks = html.as_bytes().chunks(16 << 10).map(Bytes::copy_from_slice);
        futures::stream::iter(chunks.map(Ok::<_, Unjudged>))
    };
    let headers = HeaderMap::new();
    let cap = 128 << 10;
    let mut inspector = new(&rules);
    let mut judging = judge(&rules, 200, &headers);
    let held =
        crate::judge::judges::wait(hold(&mut chunks(), &mut inspector, &mut judging, cap)).unwrap();
    assert_eq!(held.judgement, None);
    assert!(!held.ended);
    assert_eq!(held.bytes(), cap);
}

#[test]
fn a_count_as_a_share_of_another_is_read_once_the_document_ended() {
    let rules = rules(
        "- id: thin\n  means: incomplete\n  when:\n    \
         - { fact: main_shown_text, at_most: 25, percent_of: shown_text }\n",
    );
    let headers = HeaderMap::new();
    let mut inspector = new(&rules);
    let mut judging = judge(&rules, 200, &headers);
    let start = Bytes::from_static(b"<main>ab</main>");
    inspector.feed(&start);
    assert_eq!(
        judging.look(&inspector),
        Ok(Look::Open),
        "more may be shown yet"
    );
    let rest = Bytes::from_static(b"<p>cdefgh</p>");
    inspector.feed(&rest);
    inspector.end();
    let j = crate::judge::judges::wait(judging.conclude(&mut inspector, &[start, rest])).unwrap();
    assert_eq!(j.map(|j| j.rule), Some("thin".into()), "2 of 8");
    assert_eq!(
        whole(&rules, 200, &headers, "<main>abc</main><p>defgh</p>"),
        None,
        "3 of 8"
    );
}

/// "Доступ закрыт" in windows-1251.
const DENIED_1251: &[u8] = b"\xC4\xEE\xF1\xF2\xF3\xEF \xE7\xE0\xEA\xF0\xFB\xF2";

/// The rule `yaml`'s one rule decides of `html`, sent with `content_type`.
fn rule_of(yaml: &str, content_type: Option<&str>, html: &[u8]) -> Option<String> {
    let judge = crate::judge::judges::judge_with_rules(yaml);
    let mut headers = HeaderMap::new();
    if let Some(content_type) = content_type {
        headers.insert(
            http::header::CONTENT_TYPE,
            HeaderValue::from_str(content_type).unwrap(),
        );
    }
    let mut inspector = judge.inspector(Some(DocumentKind::Sent), &headers);
    let mut judging = judge.reply(
        Reply {
            status: 200,
            headers: &headers,
            asked_url: "https://shop.example/item/1",
            final_url: "https://shop.example/item/1",
        },
        &inspector,
    );
    let document = Bytes::copy_from_slice(html);
    inspector.feed(&document);
    inspector.end();
    crate::judge::judges::wait(judging.conclude(&mut inspector, &[document]))
        .expect("the page is judged")
        .map(|j| j.rule)
}

#[test]
fn every_layer_reads_the_document_by_the_charset_its_reply_named() {
    let html = [
        b"<html><body><h1>".as_slice(),
        DENIED_1251,
        b"</h1></body></html>",
    ]
    .concat();
    let rules = [
        (
            "source",
            "- id: source\n  means: blocked\n  when: [{ fact: source, matches: 'Доступ закрыт' }]",
        ),
        (
            "body",
            "- id: body\n  means: blocked\n  when: [body: { matches: 'Доступ закрыт' }]",
        ),
        (
            "tree",
            "- id: tree\n  means: blocked\n  when: [seen: h1, xpath: \"matches(string(//h1), 'Доступ закрыт')\"]",
        ),
    ];
    for (id, yaml) in rules {
        assert_eq!(
            rule_of(yaml, Some("text/html; charset=windows-1251"), &html),
            Some(id.to_string()),
            "{id}"
        );
        assert_eq!(
            rule_of(yaml, Some("text/html"), &html),
            None,
            "{id} read as UTF-8"
        );
    }
}

#[test]
fn a_document_names_its_charset_in_its_meta_when_its_reply_named_none() {
    let html = [
        br#"<html><head><meta http-equiv="Content-Type" content="text/html; charset=windows-1251"></head><body><h1>"#.as_slice(),
        DENIED_1251,
        b"</h1></body></html>",
    ]
    .concat();
    let yaml = "- id: body\n  means: blocked\n  when: [body: { matches: 'Доступ закрыт' }]";
    assert_eq!(rule_of(yaml, None, &html), Some("body".into()));
    assert_eq!(
        rule_of(yaml, Some("text/html; charset=utf-8"), &html),
        None,
        "the reply's charset comes first"
    );
}

#[test]
fn a_shell_is_incomplete() {
    let rules = seed();
    let j = whole(
        &rules,
        200,
        &HeaderMap::new(),
        r#"<html><head><script src="/main.js"></script></head><body><div id="root"></div></body></html>"#,
    )
    .unwrap();
    assert_eq!(
        (j.means, j.rule.as_str()),
        (Means::Incomplete, "empty-shell")
    );
}

#[test]
fn markup_the_tokenizer_cannot_read_is_not_judged() {
    let rules = rules(RULES);
    let headers = HeaderMap::new();
    let mut inspector = new(&rules);
    let mut judging = judge(&rules, 200, &headers);
    // Markup that drives the tokenizer into a state it cannot tell without the tree (lol_html's own
    // example).
    let document = Bytes::from_static(
        b"<title>Hi</title><select><xmp><script>\"use strict\";</script></select><p>more</p>",
    );
    inspector.feed(&document);
    assert!(
        matches!(judging.look(&inspector), Err(Unjudged::Tokenizer(_))),
        "nothing more is looked at"
    );
    inspector.end();
    let concluded = crate::judge::judges::wait(judging.conclude(&mut inspector, &[document]));
    assert!(
        matches!(concluded, Err(Unjudged::Tokenizer(_))),
        "{concluded:?}"
    );
}

#[test]
fn an_expression_that_cannot_be_evaluated_fails_the_judgement() {
    // `shown-length()` takes nodes; a string is no error to the compiler.
    let rules = rules(
        "- id: reads-a-string\n  means: blocked\n  when: [xpath: \"shown-length('words') > 0\"]\n",
    );
    let mut inspector = new(&rules);
    let document = Bytes::from_static(b"<p>words</p>");
    inspector.feed(&document);
    inspector.end();
    let concluded = crate::judge::judges::wait(
        judge(&rules, 200, &HeaderMap::new()).conclude(&mut inspector, &[document]),
    );
    let Err(Unjudged::Expression { rule, problem }) = concluded else {
        panic!("{concluded:?}");
    };
    assert_eq!(rule, "reads-a-string");
    assert!(problem.contains("takes nodes"), "{problem}");
}

/// A rule that reads whether the page was sent home, of addresses the URL cleaning rules refuse,
/// cannot be answered.
#[test]
fn an_address_the_cleaning_rules_refuse_fails_a_rule_that_reads_it() {
    let rules = rules("- id: home\n  means: sent-home\n  when: [url: sent-home]\n");
    let headers = HeaderMap::new();
    let judged = |rules: &Arc<Compiled>| {
        let mut judging = Judging::new(
            rules.clone(),
            Reply {
                status: 200,
                headers: &headers,
                asked_url: "https://shop.example/item/1",
                final_url: "https://shop.example/",
            },
            Some(DocumentKind::Sent),
            1_000_000,
            Arc::new(nr_testing::site::Refuses("shop.example")),
        );
        let mut inspector = new(rules);
        let document = Bytes::from_static(b"<p>words</p>");
        inspector.feed(&document);
        inspector.end();
        crate::judge::judges::wait(judging.conclude(&mut inspector, &[document]))
    };
    let concluded = judged(&rules);
    let Err(Unjudged::Address { rule, problem }) = &concluded else {
        panic!("{concluded:?}");
    };
    assert_eq!(rule, "home");
    assert!(problem.contains("https://shop.example/item/1"), "{problem}");
    assert_eq!(judged(&self::rules(RULES)), Ok(None));
}

#[test]
fn a_drawing_that_cannot_be_lined_up_fails_the_judgement() {
    let rules = rules(
        "- id: shows-nothing\n  means: incomplete\n  when: [xpath: \"shown-length(/html/body) = 0\"]\n",
    );
    let page = format!("<body>{}</body>", "<p>a</p>".repeat(1001));
    let judged = |drawing: crate::judge::page::Drawing| {
        let mut inspector =
            Inspector::new(&rules, Some(DocumentKind::Drawn), Some("utf-8"), 2 << 20);
        let document = Bytes::from(page.clone());
        inspector.feed(&document);
        inspector.end();
        let mut judging = judge(&rules, 200, &HeaderMap::new()).drawn(drawing);
        crate::judge::judges::wait(judging.conclude(&mut inspector, &[document]))
    };
    let of_another_page = crate::judge::page::Drawing {
        elements: format!("body{}", " div".repeat(1001)),
        undrawn: vec![],
    };
    let concluded = judged(of_another_page);
    assert!(
        matches!(concluded, Err(Unjudged::Drawing(_))),
        "{concluded:?}"
    );
    let its_own = crate::judge::page::Drawing {
        elements: format!("body{}", " p".repeat(1001)),
        undrawn: vec![],
    };
    assert_eq!(
        judged(its_own),
        Ok(None),
        "read as drawn: it shows its words"
    );
}

/// A drawn page longer than the judge reads (its inspection's bound).
#[test]
fn a_drawn_page_past_the_parse_bound_is_read_as_drawn_for_the_part_parsed() {
    let rules = rules(
        "- id: shows-nothing\n  means: incomplete\n  when: [xpath: \"shown-length(/html/body) = 0\"]\n",
    );
    let paragraph = "<p>words</p>";
    let page = format!("<body>{}</body>", paragraph.repeat(3000));
    // About the first 500 paragraphs are read.
    let bound = 500 * paragraph.len();
    let judged = |undrawn: Vec<u32>| {
        let mut inspector = Inspector::new(&rules, Some(DocumentKind::Drawn), Some("utf-8"), bound);
        let document = Bytes::from(page.clone());
        inspector.feed(&document);
        inspector.end();
        let drawing = crate::judge::page::Drawing {
            elements: format!("body{}", " p".repeat(3000)),
            undrawn,
        };
        let mut judging = judge(&rules, 200, &HeaderMap::new()).drawn(drawing);
        crate::judge::judges::wait(judging.conclude(&mut inspector, &[document]))
            .map(|judgement| judgement.map(|judgement| judgement.rule))
    };
    assert_eq!(
        judged(vec![]),
        Ok(None),
        "read as drawn: it shows its words"
    );
    assert_eq!(
        judged(vec![0, 3001]),
        Ok(Some("shows-nothing".to_string())),
        "none of it drawn: it shows nothing"
    );
}

/// A page whose head holds more scripts and style sheets than the judge's bound before its body,
/// as CNN's home page holds 3.3 MiB of them: its body is read, and it is no shell.
#[test]
fn a_head_of_scripts_past_the_bound_is_read_to_the_body() {
    let limits = crate::judge::Limits::default();
    let code = format!("<script>{}</script>", "window.a = 1;".repeat(5000));
    let sheet = format!("<style>{}</style>", ".a{color:red}".repeat(5000));
    let paragraph = format!(
        "<p>{}</p>",
        "The keeper climbed the tower at dusk and lit the lamp. ".repeat(5)
    );
    let page = format!(
        "<!doctype html><html><head><title>News</title>{}</head><body><main><h1>News</h1>{}\
         </main><script src=\"/app.js\"></script></body></html>",
        format!("{code}{sheet}").repeat(26),
        paragraph.repeat(10)
    );
    assert!(page.len() > 3 << 20);
    let rules = seed();
    let headers = HeaderMap::new();

    // As sent, in chunks, held whole.
    let chunks = page.as_bytes().chunks(16 << 10).map(Bytes::copy_from_slice);
    let mut body = futures::stream::iter(chunks.map(Ok::<_, Unjudged>));
    let mut inspector = Inspector::new(
        &rules,
        Some(DocumentKind::Sent),
        Some("utf-8"),
        limits.inspect_max_bytes,
    );
    let mut judging = judge(&rules, 200, &headers);
    let held =
        crate::judge::judges::wait(hold(&mut body, &mut inspector, &mut judging, usize::MAX))
            .unwrap();
    assert!(held.ended);
    assert_eq!(held.judgement, None);

    // As drawn, in one chunk, by a judge of the default limits.
    let reply = Reply {
        status: 200,
        headers: &headers,
        asked_url: "https://news.example/",
        final_url: "https://news.example/",
    };
    let judged = crate::judge::judges::wait(crate::judge::judges::base().drawn(
        reply,
        Bytes::from(page),
        None,
        &[],
        None,
    ))
    .expect("the page is judged");
    assert_eq!(judged.held.judgement, None);
}

#[test]
fn a_check_is_drawn_where_its_vendor_says() {
    let set = crate::judge::judges::layered(&[
        (
            "vendors.yaml",
            "- id: acme\n  checks: { captcha: '#acme-box' }\n- id: other\n",
        ),
        (
            "rules.yaml",
            "- id: acme-captcha\n  vendor: acme\n  means: challenged\n  check: captcha\n  \
             when: [{ fact: source, matches: 'acme-box' }]\n\
             - id: other-captcha\n  vendor: other\n  means: challenged\n  check: captcha\n  \
             when: [{ fact: source, matches: 'other-box' }]\n",
        ),
    ])
    .set();
    let j = whole(&set, 200, &HeaderMap::new(), "<div id=acme-box></div>").unwrap();
    assert_eq!(
        (j.rule.as_str(), j.drawn_in.as_deref()),
        ("acme-captcha", Some("#acme-box"))
    );
    let j = whole(&set, 200, &HeaderMap::new(), "<div id=other-box></div>").unwrap();
    assert_eq!((j.rule.as_str(), j.drawn_in), ("other-captcha", None));
}

/// Where a live page's frames stand is what its tool told of them, not what their elements' `src`
/// says.
#[test]
fn a_frame_is_read_where_its_document_went() {
    let rules = rules(
        r"
- id: frame-refused
  means: blocked
  when: [&refused { fact: frame_urls, matches: 'check\.example/refused' }]
- id: frame-checks
  means: challenged
  check: passes-by-itself
  when:
    - { fact: frame_srcs, matches: 'check\.example/' }
    - not: *refused
",
    );
    let html = r#"<title>Shop</title><iframe src="https://check.example/checking"></iframe>"#;
    let judged = |frames: Option<Vec<String>>| {
        let headers = HeaderMap::new();
        let mut inspector = new(&rules);
        let document = Bytes::copy_from_slice(html.as_bytes());
        inspector.feed(&document);
        inspector.end();
        let mut judging = judge(&rules, 200, &headers);
        if let Some(frames) = frames {
            judging = judging.measured(Measurements {
                frames: Frames::of(frames.iter().map(String::as_str)),
                ..Measurements::default()
            });
        }
        crate::judge::judges::wait(judging.conclude(&mut inspector, &[document]))
            .expect("the page is judged")
            .map(|j| j.rule)
    };
    let checking = "https://check.example/checking".to_string();
    // Not live: its markup alone.
    assert_eq!(judged(None).as_deref(), Some("frame-checks"));
    // Live, its frame still on the check.
    assert_eq!(
        judged(Some(vec![checking.clone()])).as_deref(),
        Some("frame-checks")
    );
    // Its frame went on to the refusal, its element's `src` unchanged.
    assert_eq!(
        judged(Some(vec!["https://check.example/refused?t=1".into()])).as_deref(),
        Some("frame-refused")
    );
    // A frame's address is read to its bound, the frames to theirs.
    let past = |n: usize| format!("https://a.example/{}check.example/refused", "x".repeat(n));
    assert_eq!(
        judged(Some(vec![past(400)])).as_deref(),
        Some("frame-refused")
    );
    assert_eq!(
        judged(Some(vec![past(500)])).as_deref(),
        Some("frame-checks")
    );
    let mut many = vec![checking; 32];
    many.push("https://check.example/refused".into());
    assert_eq!(judged(Some(many)).as_deref(), Some("frame-checks"));
}

/// As its document commits a live page is judged by its reply alone: the rules that read only the
/// reply decide, whatever rule reading the document would rank before them, and the page is not
/// taken as loading.
#[test]
fn a_reply_alone_is_judged_by_the_rules_that_read_only_it() {
    let judge = crate::judge::judges::judge_with_rules(
        r"
- id: acme-page
  vendor: acme
  means: blocked
  when: [{ fact: source, matches: 'acme' }]
- id: acme-header
  vendor: acme
  means: challenged
  check: passes-by-itself
  when: [status: 429, header: { name: x-acme-ct }]
- id: acme-mixed
  vendor: acme
  means: challenged
  check: passes-by-itself
  when: [status: 403, { fact: source, matches: 'acme' }]
- id: site-not-found
  means: not-found
  when: [status: 404]
",
    );
    let replied = |status: u16, headers: &HeaderMap| {
        judge
            .replied(
                Reply {
                    status,
                    headers,
                    asked_url: "https://shop.example/item/1",
                    final_url: "https://shop.example/item/1",
                },
                // Not parsed yet: a page still loading.
                Measurements {
                    runs: Some(crate::judge::Runs::Browser),
                    ..Measurements::default()
                },
            )
            .expect("the reply is judged")
    };
    let mut headers = HeaderMap::new();
    headers.insert("x-acme-ct", HeaderValue::from_static("1"));
    let j = replied(429, &headers).expect("a check");
    assert_eq!(
        (j.means, j.rule.as_str(), j.vendor.as_deref()),
        (Means::Challenged, "acme-header", Some("acme"))
    );
    // A rule that reads the document too is not asked: what the document says is not read yet.
    assert_eq!(replied(403, &HeaderMap::new()), None);
    // What the reply says decides, whatever it means; a page that shows nothing yet is not
    // taken as loading.
    assert_eq!(
        replied(404, &HeaderMap::new()).map(|j| j.rule),
        Some("site-not-found".into())
    );
    assert_eq!(replied(200, &HeaderMap::new()), None);
}

#[test]
fn seconds_or_a_date() {
    assert_eq!(retry_after_ms("120", 0), Some(120_000));
    assert_eq!(retry_after_ms(" 7 ", 0), Some(7_000));
    assert_eq!(retry_after_ms("0", 0), None);
    // Sun, 06 Nov 1994 08:49:37 GMT is 784111777 s after the epoch.
    let now = 784_111_777_000 - 30_000;
    assert_eq!(
        retry_after_ms("Sun, 06 Nov 1994 08:49:37 GMT", now),
        Some(30_000)
    );
    assert_eq!(
        retry_after_ms("Sun, 06 Nov 1994 08:49:37 GMT", now + 60_000),
        None
    );
    assert_eq!(retry_after_ms("soon", 0), None);
    assert_eq!(retry_after_ms("-5", 0), None);
    assert_eq!(retry_after_ms("", 0), None);
}
