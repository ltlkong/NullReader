use std::path::PathBuf;

use super::*;
use crate::judge::compile::Compiled;
use crate::judge::judges::{base_dir, read_dirs};

/// `sets` merged and, as a take does, compiled: the merged set.
fn taken(sets: &[NamedSet]) -> Result<Option<Seeds>, SeedError> {
    let Some(seeds) = merge(sets)? else {
        return Ok(None);
    };
    Compiled::compile(seeds.clone())?;
    Ok(Some(seeds))
}

/// The base seed directory as read, and one more holding `files`.
fn layered(files: &[(&'static str, &str)]) -> Result<Option<Seeds>, SeedError> {
    taken(&[base(), dir("extra", files)])
}

fn base() -> NamedSet {
    let path = base_dir();
    NamedSet {
        name: path.display().to_string(),
        files: nr_shared::seed::files::read_dir(&path).unwrap(),
    }
}

fn dir(name: &str, files: &[(&'static str, &str)]) -> NamedSet {
    NamedSet {
        name: name.into(),
        files: files
            .iter()
            .map(|(n, t)| ((*n).to_string(), t.to_string()))
            .collect(),
    }
}

fn err(files: &[(&'static str, &str)]) -> String {
    layered(files).unwrap_err().to_string()
}

#[test]
fn the_base_directory_is_a_whole_set() {
    let read = read_dirs(&[base_dir()]).unwrap();
    assert!(read.activity.is_some() && read.probe.is_some());
    assert!(!read.interception.block.is_empty());
    assert!(read.vendors.is_empty(), "the core names no vendor");
    assert!(read.rules.iter().all(|r| r.vendor.is_none()));
}

#[test]
fn an_id_twice_names_both_files() {
    let rule = "- id: status-403\n  means: refused\n  when: [status: 403]\n";
    let e = err(&[("rules.yaml", rule)]);
    let written = base_dir().join("rules.yaml");
    assert!(
        e.starts_with(&format!(
            "rule \"status-403\" is written twice: {}: item ",
            written.display()
        )),
        "{e}"
    );
    assert!(
        e.ends_with("and extra/rules.yaml: item 1 (id \"status-403\")"),
        "{e}"
    );
    let e = err(&[("checks.yaml", "- { id: captcha, passes: by-a-person }\n")]);
    assert!(e.starts_with("check \"captcha\" is written twice: "), "{e}");
    let e = err(&[("lists.yaml", "- { id: error-names, words: [x] }\n")]);
    assert!(
        e.starts_with("list \"error-names\" is written twice: "),
        "{e}"
    );
    let twice = "- id: v\n- id: v\n";
    let e = taken(&[base(), dir("extra", &[("vendors.yaml", twice)])])
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("extra/vendors.yaml: item 1") && e.contains("extra/vendors.yaml: item 2"),
        "{e}"
    );
}

#[test]
fn a_rule_names_only_what_is_declared_at_or_before_it() {
    let rule = "- id: x-blocked\n  vendor: x\n  means: blocked\n  when: [status: 200]\n";
    let e = err(&[("rules.yaml", rule)]);
    assert_eq!(
        e,
        "extra/rules.yaml: item 1 (id \"x-blocked\"): vendor `x` is declared in no vendors.yaml \
         of this set or one before"
    );
    // Declared in the same directory: it holds.
    let read = layered(&[("rules.yaml", rule), ("vendors.yaml", "- id: x\n")])
        .unwrap()
        .unwrap();
    assert!(read.rules.iter().any(|r| r.id == "x-blocked"));
    // Declared only in a later directory: it does not.
    let e = taken(&[
        base(),
        dir("first", &[("rules.yaml", rule)]),
        dir("second", &[("vendors.yaml", "- id: x\n")]),
    ])
    .unwrap_err()
    .to_string();
    assert!(e.starts_with("first/rules.yaml: item 1"), "{e}");
    let check = "- id: y\n  means: challenged\n  check: hold-tight\n  when: [status: 200]\n";
    let e = err(&[("rules.yaml", check)]);
    assert!(
        e.contains("check `hold-tight` is declared in no checks.yaml"),
        "{e}"
    );
}

#[test]
fn a_bad_item_is_named_where_it_is_written() {
    let bad = "- id: bad\n  means: refused\n  when: [{ fact: title, at_least: 1 }]\n";
    let e = err(&[("rules.yaml", bad)]);
    assert!(
        e.starts_with("extra/rules.yaml: item 1 (id \"bad\"): "),
        "{e}"
    );
    let unnamed = "- id: wall\n  means: challenged\n  when: [status: 200]\n";
    assert_eq!(
        err(&[("rules.yaml", unnamed)]),
        "extra/rules.yaml: item 1 (id \"wall\"): a `challenged` rule names its `check`"
    );
    let e = err(&[("checks.yaml", "- { id: c, passes: by-luck }\n")]);
    assert!(e.starts_with("extra/checks.yaml: "), "{e}");
    let e = err(&[("lists.yaml", "- { id: l, words: [a], extra: 1 }\n")]);
    assert!(e.starts_with("extra/lists.yaml: "), "{e}");
}

/// A part of a page a rule's sign and its decision both find is a selector list of the rules' own,
/// in any directory: read by `seen` or `empty` and by `list()`, and selectors whether read or not.
#[test]
fn a_rules_selector_list_is_read_by_its_id() {
    let parts = "- { id: extra-parts, selectors: ['[data-extra]'] }\n";
    let rule = "- id: extra-part\n  means: incomplete\n  when:\n    - empty: { list: extra-parts }\n    - xpath: list('extra-parts')[not(drawn(.))]\n";
    assert!(layered(&[("lists.yaml", parts), ("rules.yaml", rule)]).is_ok());
    assert!(layered(&[("lists.yaml", parts)]).is_ok());
    let e = err(&[(
        "lists.yaml",
        "- { id: extra-parts, selectors: ['a > > b'] }\n",
    )]);
    assert!(e.starts_with("list `extra-parts`: "), "{e}");
    let e = err(&[("rules.yaml", rule)]);
    assert!(
        e.ends_with("empty { list: extra-parts }: no selector list of lists.yaml"),
        "{e}"
    );
}

/// The probe's loader names are the pattern of conditions.yaml the rules' loader signs read, which
/// the probe and `loaders()` read in any case: its leading `(?i)` is theirs.
#[test]
fn the_probes_loader_names_are_a_pattern_of_conditions_yaml() {
    let with_probe = |named: &str| {
        let mut set = base();
        let probe =
            set.files["probe.yaml"].replace("named: $loader-names", &format!("named: {named}"));
        set.files.insert("probe.yaml".into(), probe);
        taken(&[set])
    };
    let seeds = with_probe("$loader-names").unwrap().unwrap();
    let probe = Compiled::compile(seeds).unwrap().probe();
    let named = &probe.params.loaders.named;
    assert!(
        named.starts_with("skeleton|") && named.ends_with("|animate-pulse"),
        "{named}"
    );
    assert!(with_probe("'spinner|loader'").is_ok());
    for (named, says) in [
        (
            "$nope",
            "$nope: no condition of conditions.yaml written as one string (a pattern)",
        ),
        (
            "$titles",
            "$titles: no condition of conditions.yaml written as one string (a pattern)",
        ),
        (
            "$no-results-words",
            "$no-results-words: read in any case, its pattern begins with (?i)",
        ),
    ] {
        assert_eq!(
            with_probe(named).unwrap_err().to_string(),
            format!("probe.yaml: loaders.named: {says}")
        );
    }
}

#[test]
fn activity_and_probe_are_in_one_directory() {
    let activity = std::fs::read_to_string(base_dir().join("activity.yaml")).unwrap();
    let e = err(&[("activity.yaml", &activity)]);
    assert!(e.starts_with("activity.yaml is in two seed sets: "), "{e}");
    // The base directory without it: no set.
    let mut without = base();
    without.files.retain(|name, _| name != "activity.yaml");
    let e = taken(&[without]).unwrap_err().to_string();
    assert_eq!(e, "no activity.yaml");
}

#[test]
fn interception_items_merge() {
    // Block items of a later directory are added to the base's.
    let mine = "block:\n- id: mine\n  rule: '||mine.example^$script'\n  why: a test\n";
    let read = layered(&[("interception.yaml", mine)]).unwrap().unwrap();
    let block = &read.interception.block;
    assert!(
        block.iter().any(|i| i.id == "medallia-survey") && block.iter().any(|i| i.id == "mine")
    );
    // An id twice names both files.
    let e = err(&[(
        "interception.yaml",
        "block:\n- id: medallia-survey\n  rule: '||x.example^$script'\n  why: w\n",
    )]);
    assert!(
        e.starts_with("interception item \"medallia-survey\" is written twice: ")
            && e.ends_with("and extra/interception.yaml: item 1 (id \"medallia-survey\")"),
        "{e}"
    );
}

#[test]
fn a_sister_brands_least_characters_are_one_directorys_and_at_least_one() {
    let read = layered(&[]).unwrap().unwrap();
    assert_eq!(read.interception.sister_brand_characters, Some(4));
    // Given by a second directory too: refused, naming both.
    let e = err(&[("interception.yaml", "sister_brand_characters: 3\n")]);
    assert!(
        e.starts_with("interception.yaml's sister_brand_characters is in two seed sets: ")
            && e.ends_with(" and extra/interception.yaml"),
        "{e}"
    );
    // The base directory with it changed, or without it.
    let given = |value: Option<&str>| {
        let mut changed = base();
        for (name, text) in &mut changed.files {
            if name == "interception.yaml" {
                let line = text
                    .lines()
                    .find(|l| l.starts_with("sister_brand_characters:"))
                    .unwrap()
                    .to_string();
                let now = value.map_or(String::new(), |v| format!("sister_brand_characters: {v}"));
                *text = text.replace(&line, &now);
            }
        }
        taken(&[changed]).map(drop).map_err(|e| e.to_string())
    };
    given(Some("1")).unwrap();
    assert_eq!(
        given(None).unwrap_err(),
        "interception.yaml: no sister_brand_characters"
    );
    assert_eq!(
        given(Some("0")).unwrap_err(),
        "interception.yaml: sister_brand_characters is at least 1 character"
    );
    for wrong in ["-1", "four", "[4]"] {
        let e = given(Some(wrong)).unwrap_err();
        assert!(e.contains("interception.yaml: "), "{wrong}: {e}");
    }
}

#[test]
fn the_interception_seed_is_strict() {
    // The old shape, a list of items, is no map.
    let e = err(&[(
        "interception.yaml",
        "- id: x\n  list: https://l.example/x.txt\n",
    )]);
    assert!(e.starts_with("extra/interception.yaml: "), "{e}");
    let e = err(&[("interception.yaml", "blocks: []\n")]);
    assert!(e.starts_with("extra/interception.yaml: "), "{e}");
    let e = err(&[(
        "interception.yaml",
        "block:\n- id: x\n  lists: https://l.example/x\n",
    )]);
    assert!(e.starts_with("extra/interception.yaml: "), "{e}");
    let e = err(&[("interception.yaml", "store: {}\n")]);
    assert!(e.starts_with("extra/interception.yaml: "), "{e}");
}

#[test]
fn nothing_in_any_directory_is_no_set() {
    assert!(
        taken(&[dir("a", &[]), dir("b", &[("rules.yaml", "# none\n")])])
            .unwrap()
            .is_none()
    );
    let e = read_dirs(&[PathBuf::from("/nowhere/judge")]).unwrap_err();
    assert_eq!(e, "seed directory /nowhere/judge is not there");
}

#[test]
fn where_a_vendor_draws_a_check_names_a_declared_check_by_a_selector() {
    // The set is compiled as it is taken.
    let compile = |vendors: &str| layered(&[("vendors.yaml", vendors)]).map(drop);
    compile("- id: x\n  checks: { captcha: '#x-box' }\n").unwrap();
    let e = compile("- id: x\n  checks: { hold-tight: '#x-box' }\n").unwrap_err();
    assert!(
        e.to_string()
            .contains("`x` draws `hold-tight`: no such kind of check"),
        "{e}"
    );
    let e = compile("- id: x\n  checks: { captcha: 'div[' }\n").unwrap_err();
    assert!(
        e.to_string().contains("`x` draws `captcha` in \"div[\""),
        "{e}"
    );
}

#[test]
fn shared_hosting_domains_of_every_directory_are_merged_each_once() {
    let base = layered(&[]).unwrap().unwrap().interception.shared_hosting;
    assert!(base.iter().any(|item| item.domain == "cloudfront.net"));
    let read = layered(&[(
        "interception.yaml",
        "shared_hosting:\n- { domain: hosting.example, why: w }\n",
    )])
    .unwrap()
    .unwrap();
    let domains: Vec<&str> = read
        .interception
        .shared_hosting
        .iter()
        .map(|item| item.domain.as_str())
        .collect();
    assert_eq!(domains.len(), base.len() + 1);
    assert_eq!(domains.last(), Some(&"hosting.example"));
    assert!(domains.contains(&"cloudfront.net"));
    // A domain written in two directories: refused, naming both.
    let e = err(&[(
        "interception.yaml",
        "shared_hosting:\n- { domain: cloudfront.net, why: w }\n",
    )]);
    assert!(
        e.starts_with("shared hosting domain \"cloudfront.net\" is written twice: ")
            && e.ends_with("and extra/interception.yaml: item 1 (id \"cloudfront.net\")"),
        "{e}"
    );
    // A domain that is not a host name in lower case refuses the set.
    let e = err(&[(
        "interception.yaml",
        "shared_hosting:\n- { domain: '*.Hosting.example', why: w }\n",
    )]);
    assert!(
        e.contains("interception.yaml: shared hosting domain \"*.Hosting.example\""),
        "{e}"
    );
}
