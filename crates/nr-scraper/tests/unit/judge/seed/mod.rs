//! The base seed directory's rules over its cases.

use std::path::PathBuf;

use crate::judge::judges::{base as base_judge, judged};
use nr_shared::model::Means;
use nr_testing::judge::{base_cases, base_dir, cases};

/// The base directory with its cases.
fn base() -> [(PathBuf, PathBuf); 1] {
    [(base_dir(), base_cases())]
}

#[test]
fn the_base_set_judges_its_cases() {
    cases::every_set_judges_its_cases(&base());
}

#[test]
fn the_base_cases_cover_every_means() {
    cases::every_sets_cases_cover_every_vendor_and_every_means(&base());
}

#[test]
fn every_base_case_is_delivered_or_fails_its_step_by_its_judgement() {
    cases::every_case_is_delivered_or_fails_its_step_by_its_judgement(&base());
}

/// The base directory's cases name no vendor.
#[test]
fn the_base_cases_name_no_vendor() {
    let named = cases::vendors_expected(&base_cases());
    assert!(named.is_empty(), "{named:?}");
}

#[tokio::test]
async fn a_table_with_column_headers_and_no_body_rows_can_need_rendering() {
    let judge = base_judge();
    // Keep the surrounding document long enough to exercise partial content rather than an
    // empty shell.
    let description =
        "The register lists the storage site and the current number of items. ".repeat(40);
    let table = |scripts: &str, rows: &str| {
        format!(
            "<!doctype html><html><head><title>Inventory register</title>{scripts}</head>\
             <body><main><h1>Inventory register</h1><p>{description}</p>\
             <table id='inventory'><thead><tr><th>Site</th><th>Count</th></tr></thead>\
             <tbody>{rows}</tbody></table></main></body></html>"
        )
    };
    let script = "<script src='/inventory.js' defer></script>";
    let empty = table(script, "");
    let decision = judged(&judge, 200, &empty).await.unwrap();
    assert_eq!(decision.means, Means::Incomplete);
    assert_eq!(decision.rule, "table-rows-undrawn");
    assert!(judged(&judge, 200, &table("", "")).await.is_none());
    let filled = table(script, "<tr><td>North</td><td>12</td></tr>");
    assert!(judged(&judge, 200, &filled).await.is_none());
}
