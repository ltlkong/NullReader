use nr_testing::site::{Drops, PassThrough, Refuses};

use super::*;

fn validate(
    req: ScrapeRequest,
    limits: &Limits,
    allow_private: bool,
) -> Result<ValidRequest, ApiError> {
    super::validate(req, limits, allow_private, &PassThrough)
}

#[test]
fn the_url_is_cleaned_by_the_given_cleaner() {
    let r = req("https://example.com/a?track=1&q=x");
    let v = super::validate(r.clone(), &Limits::default(), false, &Drops("track")).unwrap();
    assert_eq!(v.url.url, "https://example.com/a?q=x");
    assert_eq!(v.original_url, "https://example.com/a?track=1&q=x");
    let kept = validate(r, &Limits::default(), false).unwrap();
    assert_eq!(kept.url.url, "https://example.com/a?q=x&track=1");
}

/// A URL the cleaning rules refuse is refused, saying which of them.
#[test]
fn a_url_the_cleaning_rules_refuse_is_refused() {
    let r = req("https://tracker.example/c?id=1");
    let err =
        super::validate(r, &Limits::default(), false, &Refuses("tracker.example")).unwrap_err();
    assert_eq!(err.code, "refused_url");
    assert!(
        err.message.contains("\"tracker.example\""),
        "{}",
        err.message
    );
}

#[test]
fn a_url_without_a_scheme_is_refused() {
    let err = validate(req("example.com/a"), &Limits::default(), false).unwrap_err();
    assert_eq!(err.code, "invalid_url");
    assert!(err.message.contains("no scheme"), "{}", err.message);
}

fn req(url: &str) -> ScrapeRequest {
    serde_json::from_value(serde_json::json!({ "url": url, "formats": ["text-a"] })).unwrap()
}

fn bare(url: &str) -> ScrapeRequest {
    serde_json::from_value(serde_json::json!({ "url": url })).unwrap()
}

#[test]
fn defaults_from_contract() {
    let limits = Limits {
        default_formats: vec![Format::from_static("text-a"), Format::from_static("text-b")],
        ..Limits::default()
    };
    let v = validate(bare("https://example.com/a"), &limits, false).unwrap();
    assert_eq!(v.url.url, "https://example.com/a");
    assert_eq!(v.original_url, "https://example.com/a");
    assert_eq!(v.formats, limits.default_formats);
    assert!(v.sync);
    // Named formats replace the default.
    assert_eq!(
        validate(req("https://example.com/a"), &limits, false)
            .unwrap()
            .formats,
        vec![Format::from_static("text-a")]
    );
}

#[test]
fn the_actions_waits_fit_the_time_a_scrape_is_given() {
    let l = Limits {
        deadlines: Deadlines {
            scrape: 5_000,
            ..Deadlines::default()
        },
        ..Limits::default()
    };
    let mut r = req("https://example.com");
    r.actions = vec![Action::Wait { ms: 4_999 }];
    assert!(validate(r.clone(), &l, false).is_ok());
    r.actions = vec![Action::Wait { ms: 5_000 }];
    let err = validate(r, &l, false).unwrap_err();
    assert_eq!(err.code, "invalid_actions");
    assert!(
        err.message.contains("5000 ms a scrape is given"),
        "{}",
        err.message
    );
}

#[test]
fn unknown_fields_are_refused() {
    for body in [
        serde_json::json!({"url": "https://example.com", "engine": "light"}),
        serde_json::json!({"url": "https://example.com", "timeout": 5000}),
        serde_json::json!({"url": "https://example.com", "actions": [{"type": "scroll", "by": 3}]}),
    ] {
        assert!(
            serde_json::from_value::<ScrapeRequest>(body.clone()).is_err(),
            "{body}"
        );
    }
}

#[test]
fn dedupes_formats_in_order() {
    let (a, b) = (Format::from_static("text-b"), Format::from_static("text-a"));
    let f = dedupe_formats(vec![a.clone(), b.clone(), a.clone(), b.clone()]);
    assert_eq!(f, vec![a, b]);
}

#[test]
fn without_a_default_formats_are_required() {
    let mut r = req("https://example.com");
    r.formats.clear();
    let err = validate(r, &Limits::default(), false).unwrap_err();
    assert_eq!(err.code, "invalid_formats");
    assert!(
        err.message.contains("no default formats"),
        "{}",
        err.message
    );
}

#[test]
fn ssrf_guard() {
    let err = validate(req("http://127.0.0.1:6379/"), &Limits::default(), false).unwrap_err();
    assert_eq!(err.code, "forbidden_host");
    assert!(validate(req("http://127.0.0.1:6379/"), &Limits::default(), true).is_ok());
    let err = validate(req("file:///etc/passwd"), &Limits::default(), false).unwrap_err();
    assert_eq!(err.code, "invalid_url");
}

#[test]
fn url_length_cap() {
    let long = format!("https://example.com/{}", "a".repeat(9_000));
    assert_eq!(
        validate(req(&long), &Limits::default(), false)
            .unwrap_err()
            .code,
        "invalid_url"
    );
}

#[test]
fn action_limits() {
    let l = Limits::default();
    let mut r = req("https://example.com");
    r.actions = vec![Action::Scroll { screens: None }; actions::MAX_ACTIONS + 1];
    assert_eq!(
        validate(r.clone(), &l, false).unwrap_err().code,
        "invalid_actions"
    );
    r.actions = vec![Action::Click {
        selector: " ".into(),
        optional: false,
    }];
    assert_eq!(
        validate(r.clone(), &l, false).unwrap_err().code,
        "invalid_actions"
    );
    r.actions = vec![Action::Wait { ms: 40_000 }];
    assert_eq!(
        validate(r.clone(), &l, false).unwrap_err().code,
        "invalid_actions"
    );
    r.actions = vec![
        Action::Wait { ms: 500 },
        Action::Click {
            selector: "#go".into(),
            optional: false,
        },
    ];
    assert_eq!(validate(r, &l, false).unwrap().actions.len(), 2);
}

#[test]
fn country_code() {
    let mut r = req("https://example.com");
    r.country = Some(" de ".into());
    assert_eq!(
        validate(r.clone(), &Limits::default(), false)
            .unwrap()
            .country
            .as_ref()
            .map(Country::as_str),
        Some("DE")
    );
    r.country = Some("germany".into());
    assert_eq!(
        validate(r, &Limits::default(), false).unwrap_err().code,
        "invalid_country"
    );
}

/// Selectors are checked whatever the formats and go into the task as given.
#[test]
fn selectors_are_checked_and_carried() {
    let with = |selectors: serde_json::Value| -> ScrapeRequest {
        serde_json::from_value(serde_json::json!({
            "url": "https://example.com/a",
            "formats": ["text-a"],
            "selectors": selectors,
        }))
        .unwrap()
    };
    let v = validate(
        with(serde_json::json!({ "title": { "css": "h1" } })),
        &Limits::default(),
        false,
    )
    .unwrap();
    assert_eq!(v.selectors.len(), 1);
    let err = validate(
        with(serde_json::json!({ "title": { "css": "h1[" } })),
        &Limits::default(),
        false,
    )
    .unwrap_err();
    assert_eq!(err.code, "invalid_selectors");
    assert!(
        err.message.contains("selector \"title\""),
        "{}",
        err.message
    );
}

/// A parse's form of a text file asking `formats`, its time `timeout_ms`.
fn upload_form(formats: Vec<Format>, timeout_ms: Option<u64>) -> ParseForm {
    ParseForm {
        file: UploadedFile {
            bytes: bytes::Bytes::from_static(b"hi"),
            content_type: Some("text/plain".into()),
            name: None,
        },
        formats,
        sync: true,
        timeout_ms,
    }
}

#[test]
fn a_parse_form_is_checked_as_a_scrape_is() {
    let (a, b) = (Format::from_static("text-b"), Format::from_static("text-a"));
    let limits = Limits {
        default_formats: vec![b.clone()],
        ..Limits::default()
    };
    let valid = upload(
        upload_form(vec![a.clone(), a.clone()], Some(60_000)),
        &limits,
    )
    .unwrap();
    assert_eq!(
        (valid.formats, valid.sync, valid.timeout_ms),
        (vec![a], true, Some(60_000))
    );
    // None named: the deployment's default.
    let valid = upload(upload_form(Vec::new(), None), &limits).unwrap();
    assert_eq!(valid.formats, vec![b]);
    for out in [0, 3_600_001] {
        let err = upload(upload_form(Vec::new(), Some(out)), &limits).unwrap_err();
        assert_eq!(err.code, "invalid_timeout", "{out}");
    }
    let err = upload(upload_form(Vec::new(), None), &Limits::default()).unwrap_err();
    assert_eq!(err.code, "invalid_formats");
}

/// The oldest stored page a scrape names is from 0 to how long a finished task's files are kept.
#[test]
fn the_oldest_stored_page_is_bounded_by_how_long_results_are_kept() {
    let limits = Limits {
        max_age_most_ms: 86_400_000,
        ..Limits::default()
    };
    let with = |max_age_ms: Option<u64>| ScrapeRequest {
        max_age_ms,
        ..req("https://example.com/a")
    };
    for ok in [None, Some(0), Some(86_400_000)] {
        assert_eq!(
            validate(with(ok), &limits, false).unwrap().max_age_ms,
            ok,
            "{ok:?}"
        );
    }
    let err = validate(with(Some(86_400_001)), &limits, false).unwrap_err();
    assert_eq!(err.code, "invalid_max_age");
    assert!(
        err.message.contains("from 0 to 86400000"),
        "{}",
        err.message
    );
}
