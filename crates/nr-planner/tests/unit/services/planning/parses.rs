use nr_shared::model::{Artifact, ContentKind, Failure, FailureReason, ParseRecord, ParseSpec};
use uuid::Uuid;

use super::*;

fn format(name: &'static str) -> Format {
    Format::from_static(name)
}

/// A parse of `parser` that made `made` in `ms`, or failed when `failed`.
fn parse(parser: &str, made: &[&'static str], ms: u64, failed: bool) -> Parse {
    let formats: Vec<Format> = made.iter().map(|f| format(f)).collect();
    let artifacts = if failed {
        Vec::new()
    } else {
        formats
            .iter()
            .map(|f| Artifact {
                format: f.clone(),
                storage_key: format!("a/{f}"),
                size: 10,
                content_type: "text/plain".into(),
            })
            .collect()
    };
    Parse {
        spec: ParseSpec {
            task_id: Uuid::from_u128(1),
            step_id: 0,
            parser: parser.into(),
            content: ContentKind::from_static("html"),
            url: "https://a.example/".into(),
            storage_key: "d/1/0".into(),
            charset: None,
            formats,
            deadline_at_ms: 0,
            snapshots: Vec::new(),
        },
        record: Some(ParseRecord {
            step_id: 0,
            parser: parser.into(),
            instance: Some("parser-1".into()),
            artifacts,
            duration_ms: Some(ms),
            failure: failed.then(|| Failure::new(FailureReason::Engine, "it failed")),
        }),
    }
}

/// Each format's usual time is the 90th percentile of its parses' times, each parse counting for
/// every format it made.
#[test]
fn a_formats_usual_time_is_the_90th_percentile_of_its_parses() {
    let times = ParseTimes::default();
    for ms in 1..=10 {
        times.heard(&[parse("text-a", &["text-a", "text"], ms * 100, false)]);
    }
    times.heard(&[parse("text-b", &["text-b"], 50, false)]);
    let kept = |formats: &[&'static str]| {
        let formats: Vec<Format> = formats.iter().map(|f| format(f)).collect();
        times.kept(&formats)
    };
    assert_eq!(
        kept(&["text-a"]),
        Some(Kept {
            format: format("text-a"),
            ms: 900
        }),
        "the ninth of ten"
    );
    assert_eq!(kept(&["text"]).map(|k| k.ms), Some(900));
    assert_eq!(
        kept(&["text-b", "text-a"]).map(|k| k.format),
        Some(format("text-a")),
        "the longest of the formats asked"
    );
    assert_eq!(
        kept(&["text-b"]).map(|k| k.ms),
        Some(50),
        "one parse: its own"
    );
}

/// Nothing is kept back before a parse of a format is heard, nor for a task that needs no parse.
#[test]
fn nothing_is_kept_back_before_a_parse_is_heard_or_for_a_task_needing_none() {
    let times = ParseTimes::default();
    assert_eq!(times.kept(&[format("text-a")]), None, "none heard");
    assert_eq!(times.kept(&[]), None, "no parse needed");

    let mut given_up = parse("text-a", &["text-a"], 0, true);
    given_up.record.as_mut().unwrap().duration_ms = None;
    let unrecorded = Parse {
        record: None,
        ..parse("text-a", &["text-a"], 7_000, false)
    };
    times.heard(&[
        parse("text-a", &["text-a"], 9_000, true),
        given_up,
        unrecorded,
    ]);
    assert_eq!(times.kept(&[format("text-a")]), None);
}

/// Only the latest [`KEPT`] parses of a format count: older ones drop out.
#[test]
fn only_the_latest_parses_count() {
    let times = ParseTimes::default();
    for _ in 0..KEPT {
        times.heard(&[parse("text-a", &["text-a"], 10_000, false)]);
    }
    assert_eq!(times.kept(&[format("text-a")]).map(|k| k.ms), Some(10_000));
    for _ in 0..KEPT {
        times.heard(&[parse("text-a", &["text-a"], 100, false)]);
    }
    assert_eq!(times.kept(&[format("text-a")]).map(|k| k.ms), Some(100));
}
