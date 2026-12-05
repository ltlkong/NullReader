//! The base seed directory's rules over its cases.

use std::path::PathBuf;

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
