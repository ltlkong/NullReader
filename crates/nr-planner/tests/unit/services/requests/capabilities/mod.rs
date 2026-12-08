use axum::http::StatusCode;
use nr_shared::model::{EngineClass, Feature, FormatSpec};
use nr_shared::registry::{Ladder, RegisteredParser, WarmPage};
use strum::VariantArray as _;

use super::*;
use nr_testing::formats::{PAGE, SHEET};
use nr_testing::kinds::{heavy_a, heavy_b, light_a};

/// Made-up formats: the scrapers' file of the reply, an image only heavy makes, and what two
/// parsers make, one of a page and one of a sheet.
const DOC: FormatSpec = FormatSpec::new("doc-a", "html", "text/html; charset=utf-8", true);
const PICTURE: FormatSpec = FormatSpec::new("picture-a", "png", "image/png", false);
const TEXT_A: FormatSpec = FormatSpec::new("text-a", "txt", "text/plain; charset=utf-8", true);
const TABLE_A: FormatSpec = FormatSpec::new("table-a", "json", "application/json", true);
const WORDS: FormatSpec = FormatSpec::new("words-a", "txt", "text/plain", true);

fn f(spec: FormatSpec) -> Format {
    spec.format
}

/// `planner.ladder` of the tests: light, then the browser.
fn ladder() -> Ladder {
    Ladder(vec![light_a(), heavy_a()])
}

/// The request check by the tests' ladder.
fn checked(s: &Snapshot, formats: &[Format], verbs: &[Verb]) -> Result<(), ApiError> {
    check(s, Rungs::Ladder(&ladder()), formats, verbs)
}

fn snapshot(with_browser: bool, with_parser: bool) -> Snapshot {
    let mut s = Snapshot::default();
    s.scrapers.insert(
        light_a(),
        // Light may store its reply as a page or a sheet.
        Declaration::scraper(
            EngineClass::Light,
            vec![Feature::Proxy],
            vec![PAGE, SHEET],
            vec![DOC],
        )
        .acting(&[Verb::WaitFor]),
    );
    if with_browser {
        s.scrapers.insert(
            heavy_a(),
            Declaration::scraper(
                EngineClass::Heavy,
                vec![Feature::Render],
                // A browser, a page alone.
                vec![PAGE],
                vec![DOC, PICTURE],
            )
            .acting(Verb::VARIANTS),
        );
    }
    if with_parser {
        for (name, kind, outputs) in [
            ("parser-a", PAGE, vec![TEXT_A]),
            ("parser-b", SHEET, vec![TABLE_A]),
        ] {
            s.parsers.insert(
                name.into(),
                RegisteredParser {
                    declaration: Declaration::parser([(kind, outputs)]),
                },
            );
        }
    }
    let page = |kind, instance: &str| WarmPage {
        scraper: kind,
        key: nr_shared::model::WarmKey {
            origin: format!("https://{instance}.example"),
            exit: None,
        },
        instance: instance.into(),
        free: 1,
    };
    s.warm.insert(
        "https://a.example".into(),
        vec![page(light_a(), "w1"), page(light_a(), "w2")],
    );
    s.warm
        .insert("https://b.example".into(), vec![page(light_a(), "w1")]);
    if with_browser {
        s.warm
            .insert("https://c.example".into(), vec![page(heavy_a(), "c1")]);
    }
    s
}

#[test]
fn empty_registry() {
    assert_eq!(
        checked(&Snapshot::default(), &[f(TEXT_A)], &[])
            .unwrap_err()
            .code,
        "no_scrapers"
    );
}

#[test]
fn formats() {
    let s = snapshot(false, true);
    assert!(checked(&s, &[f(TEXT_A), f(DOC)], &[]).is_ok());
    let err = checked(&s, &[f(TEXT_A), f(PICTURE)], &[]).unwrap_err();
    assert_eq!(err.code, "format_unavailable");
    assert!(err.message.contains("picture-a"));
    assert!(checked(&snapshot(false, false), &[f(TEXT_A)], &[]).is_err());
    // The document as fetched needs no parser.
    assert!(checked(&snapshot(false, false), &[f(DOC)], &[]).is_ok());
}

/// A name nothing registered declares is refused with the list of what can be asked for now.
#[test]
fn an_unknown_format_is_refused_with_what_is_available() {
    let err = checked(
        &snapshot(true, true),
        &[Format::from_static("nothing-a")],
        &[],
    )
    .unwrap_err();
    assert_eq!(err.code, "format_unavailable");
    assert_eq!(
        err.message,
        "no running service can currently produce: nothing-a; \
             formats available now: doc-a, picture-a, table-a, text-a"
    );
}

#[test]
fn actions_go_to_a_kind_that_runs_their_verbs() {
    let light_only = snapshot(false, true);
    assert!(checked(&light_only, &[f(TEXT_A)], &[Verb::WaitFor]).is_ok());
    let err = checked(&light_only, &[f(TEXT_A)], &[Verb::WaitFor, Verb::Click]).unwrap_err();
    assert_eq!(err.code, "actions_unavailable");
    assert!(err.message.ends_with("wait_for, click"), "{}", err.message);
    let both = snapshot(true, true);
    assert!(checked(&both, &[f(TEXT_A), f(PICTURE)], &[Verb::Click]).is_ok());
}

/// A format a parser makes is accepted while a running scraper may output a kind the parser makes
/// it of, and refused when none may.
#[test]
fn a_parser_counts_only_for_the_kinds_a_running_scraper_may_output() {
    let mut s = snapshot(true, true);
    assert!(checked(&s, &[f(TEXT_A), f(TABLE_A)], &[]).is_ok());
    s.parsers.insert(
        "ocr".into(),
        RegisteredParser {
            declaration: Declaration::parser([(SHEET, vec![WORDS])]),
        },
    );
    assert!(checked(&s, &[f(WORDS)], &[]).is_ok());
    // The browser alone outputs no sheet: what is made of one is refused, what is made of a page is
    // not.
    s.scrapers.remove(&light_a());
    assert!(checked(&s, &[f(TEXT_A)], &[]).is_ok());
    for format in [WORDS, TABLE_A] {
        let err = checked(&s, &[f(format.clone())], &[]).unwrap_err();
        assert_eq!(err.code, "format_unavailable");
        assert!(
            err.message.contains(format.format.as_str()),
            "{}",
            err.message
        );
    }
}

#[test]
fn describes_the_declarations() {
    let limits = Limits {
        default_formats: vec![f(TEXT_A)],
        ..Limits::default()
    };
    let view = describe(&snapshot(true, true), &limits);
    assert_eq!(view.formats, vec![DOC, PICTURE, TABLE_A, TEXT_A]);
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(
        json["formats"][1],
        serde_json::json!({"format": "picture-a", "extension": "png",
            "content_type": "image/png", "text": false})
    );
    // By kind name.
    assert_eq!(json["scrapers"][1]["kind"], "light-a");
    assert_eq!(
        json["scrapers"][1]["accepts"],
        serde_json::json!({"input": "step", "class": "light", "features": ["proxy"],
            "acts": ["wait_for"], "kinds": ["page-a", "sheet-a"]})
    );
    assert_eq!(json["scrapers"][1]["warm"], 3, "each instance's state");
    assert_eq!(json["scrapers"][0]["outputs"][1]["format"], "picture-a");
    assert_eq!(json["scrapers"][0]["accepts"]["class"], "heavy");
    assert_eq!(json["scrapers"][0]["warm"], 1);
    assert_eq!(json["parsers"][0]["parser"], "parser-a");
    assert_eq!(
        json["parsers"][0]["accepts"],
        serde_json::json!({"input": "content", "kinds": [{"kind": "page-a", "makes": ["text-a"]}]})
    );
    assert_eq!(json["parsers"][1]["outputs"][0]["format"], "table-a");
    assert_eq!(
        json["limits"]["default_formats"],
        serde_json::json!(["text-a"])
    );
}

/// A request is served by the kinds the ladder lists alone, as its task is planned.
#[test]
fn only_the_kinds_the_ladder_lists_serve_a_request() {
    let s = snapshot(true, true);
    let light = Ladder(vec![light_a()]);
    let by_light =
        |formats: &[Format], verbs: &[Verb]| check(&s, Rungs::Ladder(&light), formats, verbs);
    assert!(by_light(&[f(TEXT_A)], &[]).is_ok());
    let err = by_light(&[f(PICTURE)], &[]).unwrap_err();
    assert_eq!(err.code, "format_unavailable");
    assert_eq!(
        err.message,
        "no running service can currently produce: picture-a; \
             formats available now: doc-a, table-a, text-a"
    );
    let err = by_light(&[f(TEXT_A)], &[Verb::Click]).unwrap_err();
    assert_eq!(err.code, "actions_unavailable");
    // A ladder none of whose kinds is registered serves nothing.
    let err = check(&s, Rungs::Ladder(&Ladder(vec![heavy_b()])), &[f(DOC)], &[]).unwrap_err();
    assert_eq!(err.code, "no_scrapers");
    assert!(
        err.message.starts_with(
            "no live scraper planner.ladder lists can serve a request; live scrapers: ["
        ) && err
            .message
            .ends_with(&format!("planner.ladder: [{}]", heavy_b())),
        "{}",
        err.message
    );
    let err = check(
        &s,
        Rungs::FileKind(&Ladder(vec![heavy_b()])),
        &[f(DOC)],
        &[],
    )
    .unwrap_err();
    assert!(
        err.message.starts_with(&format!(
            "planner.files_kind, {}, is not live or cannot serve a request; live scrapers: [",
            heavy_b()
        )),
        "{}",
        err.message
    );
}

#[test]
fn an_uploaded_file_is_parsed_by_the_parsers_that_make_its_formats_of_its_kind() {
    let s = snapshot(false, true);
    let made = check_file(&s, &SHEET, &[f(TABLE_A)]).unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(
        (made[0].parser.as_str(), &made[0].content, &made[0].formats),
        ("parser-b", &SHEET, &vec![f(TABLE_A)])
    );
    // A format a parser makes, but not of this kind: the request's.
    let refused = check_file(&s, &SHEET, &[f(TABLE_A), f(TEXT_A)]).unwrap_err();
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(refused.code, "invalid_formats");
    assert_eq!(
        refused.message,
        format!("text-a is not made of a file of the kind {SHEET}")
    );
    // A format no running producer makes at all: as a scrape's, naming those of the kind.
    let unavailable = check_file(&s, &SHEET, &[f(WORDS)]).unwrap_err();
    assert_eq!(unavailable.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(unavailable.code, "format_unavailable");
    assert_eq!(
        unavailable.message,
        format!(
            "no running service can currently produce: words-a; formats available now of a file \
             of the kind {SHEET}: table-a"
        )
    );
    // A scraper's own file is made of no upload.
    let refused = check_file(&s, &PAGE, &[f(DOC)]).unwrap_err();
    assert_eq!(refused.code, "invalid_formats");
}
