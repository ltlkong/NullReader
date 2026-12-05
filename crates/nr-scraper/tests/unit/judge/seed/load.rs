use super::*;
use crate::judge::judges::{base_dir, read_dirs};

/// The base seed directory as read, and one more holding `files`.
fn layered(files: &[(&'static str, &str)]) -> Result<Option<Read>, SeedError> {
    merge(&[base(), dir("extra", files)])
}

fn base() -> Dir {
    let path = base_dir();
    Dir {
        files: FILES
            .into_iter()
            .filter_map(|n| std::fs::read_to_string(path.join(n)).ok().map(|t| (n, t)))
            .collect(),
        path,
    }
}

fn dir(path: &str, files: &[(&'static str, &str)]) -> Dir {
    Dir {
        path: PathBuf::from(path),
        files: files.iter().map(|(n, t)| (*n, t.to_string())).collect(),
    }
}

fn err(files: &[(&'static str, &str)]) -> String {
    layered(files).unwrap_err().to_string()
}

#[test]
fn the_base_directory_is_a_whole_set() {
    let read = read_dirs(&[base_dir()]).unwrap().unwrap();
    assert!(read.seeds.activity.is_some() && read.seeds.probe.is_some());
    assert!(!read.seeds.interception.block.is_empty());
    assert!(read.seeds.vendors.is_empty(), "the core names no vendor");
    assert!(read.seeds.rules.iter().all(|r| r.vendor.is_none()));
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
    let e = merge(&[base(), dir("extra", &[("vendors.yaml", twice)])])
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
         of this directory or one before"
    );
    // Declared in the same directory: it holds.
    let read = layered(&[("rules.yaml", rule), ("vendors.yaml", "- id: x\n")])
        .unwrap()
        .unwrap();
    assert!(read.seeds.rules.iter().any(|r| r.id == "x-blocked"));
    // Declared only in a later directory: it does not.
    let e = merge(&[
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

#[test]
fn activity_and_probe_are_in_one_directory() {
    let activity = std::fs::read_to_string(base_dir().join("activity.yaml")).unwrap();
    let e = err(&[("activity.yaml", &activity)]);
    assert!(
        e.starts_with("activity.yaml is in two seed directories: "),
        "{e}"
    );
    // The base directory without it: no set.
    let mut without = base();
    without.files.retain(|(name, _)| *name != "activity.yaml");
    let e = merge(&[without]).unwrap_err().to_string();
    assert_eq!(e, "no activity.yaml");
}

#[test]
fn interception_items_merge() {
    // Block items of a later directory are added to the base's.
    let mine = "block:\n- id: mine\n  rule: '||mine.example^$script'\n  why: a test\n";
    let read = layered(&[("interception.yaml", mine)]).unwrap().unwrap();
    let block = &read.seeds.interception.block;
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
        merge(&[dir("a", &[]), dir("b", &[("rules.yaml", "# none\n")])])
            .unwrap()
            .is_none()
    );
    let e = read_dirs(&[PathBuf::from("/nowhere/judge")])
        .unwrap_err()
        .to_string();
    assert_eq!(e, "seed directory /nowhere/judge is not there");
}

#[test]
fn where_a_vendor_draws_a_check_names_a_declared_check_by_a_selector() {
    // The set is compiled as it is read.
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
