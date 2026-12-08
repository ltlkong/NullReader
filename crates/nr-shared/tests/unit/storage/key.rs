use super::*;

#[test]
fn artifact_key_names_its_task() {
    let task = crate::time::Clock::Wall.new_id();
    let spec = crate::model::FormatSpec::new("text-a", "txt", "text/plain", true);
    let key = artifact(task, 3, &spec);
    assert!(is_valid(&key));
    // Its name and the extension its producer declared.
    assert!(key.ends_with("/3/text-a.txt"));
    assert_eq!(task_of(&key), Some(task));
}

#[test]
fn a_tasks_own_artifact_key_names_its_task() {
    let task = crate::time::Clock::Wall.new_id();
    let spec = crate::model::FormatSpec::new("list-a", "json", "application/json", true);
    let key = task_artifact(task, &spec);
    assert!(is_artifact(&key));
    assert!(key.ends_with(&format!("/{task}/list-a.json")), "{key}");
    assert_eq!(task_of(&key), Some(task));
}

/// 2026-03-31 23:59:30 UTC, in unix ms.
const LATE_MS: u64 = 1_775_001_570_000;

/// A UUID v7 made at `ms`.
fn made_at(ms: u64) -> uuid::Uuid {
    uuid::Uuid::new_v7(uuid::Timestamp::from_unix(
        uuid::NoContext,
        ms / 1000,
        (ms % 1000) as u32 * 1_000_000,
    ))
}

/// Every file of a task is under the one prefix of the day it was made.
#[test]
fn a_tasks_files_are_under_the_day_its_id_was_made() {
    let id = made_at(LATE_MS);
    assert_eq!(task_prefix(id), format!("a/20260331/{id}/"));
    let doc = crate::model::made_up_formats::DOC;
    for key in [
        artifact(id, 2, &doc),
        snapshot(id, 2, 0),
        sheet(id, 2, 0),
        task_artifact(id, &doc),
    ] {
        assert!(key.starts_with(&task_prefix(id)), "{key}");
        assert!(is_artifact(&key), "{key}");
    }
    assert!(task_prefix(made_at(LATE_MS + 60_000)).starts_with("a/20260401/"));
}

#[test]
fn session_key_is_valid_and_has_no_task() {
    let key = session(LATE_MS);
    assert!(is_valid(&key));
    assert!(key.starts_with("s/20260331/"), "{key}");
    assert_eq!(task_of(&key), None);
}

#[test]
fn only_artifact_keys_are_artifacts() {
    assert!(is_artifact(&artifact(
        crate::time::Clock::Wall.new_id(),
        0,
        &crate::model::made_up_formats::DOC
    )));
    assert!(!is_artifact(&session(LATE_MS)));
    assert!(is_session(&session(LATE_MS)));
    assert!(!is_session(&artifact(
        crate::time::Clock::Wall.new_id(),
        0,
        &crate::model::made_up_formats::DOC
    )));
}

#[test]
fn a_resource_body_is_kept_under_its_day_and_digest() {
    let digest = "0123456789abcdef".repeat(4);
    let key = resource(&digest, LATE_MS);
    assert!(is_valid(&key));
    assert!(key.starts_with(RESOURCE_PREFIX));
    assert!(!is_artifact(&key), "never public");
    assert!(!is_session(&key));
    assert_eq!(task_of(&key), None);
    let (day, rest) = key
        .strip_prefix(RESOURCE_PREFIX)
        .unwrap()
        .split_once('/')
        .unwrap();
    assert_eq!(day, "20260331");
    assert_eq!(rest, digest);
}

#[test]
fn foreign_shapes_are_rejected() {
    for bad in [
        "",
        "/a/x",
        "a/../x",
        "a//x",
        "a/x/",
        "x/20260101/y",
        "a/has space",
    ] {
        assert!(!is_valid(bad), "{bad:?}");
    }
}
