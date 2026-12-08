use super::*;
use crate::judge::judges::base_dir;

fn named(name: &str, docs: &[(&str, &str)]) -> NamedSet {
    NamedSet {
        name: name.into(),
        files: docs
            .iter()
            .map(|(n, t)| (n.to_string(), t.to_string()))
            .collect(),
    }
}

fn base() -> NamedSet {
    NamedSet {
        name: "base".into(),
        files: nr_shared::seed::files::read_dir(&base_dir()).unwrap(),
    }
}

const RULE: &str = "- id: mine\n  means: refused\n  when: [status: 403]\n";

#[test]
fn sets_merge_as_seed_directories_do_and_errors_name_the_set() {
    let seeds = JudgeSeed::merge(&[base(), named("more", &[("rules.yaml", RULE)])]).unwrap();
    assert!(seeds.rules.iter().any(|r| r.id == "mine"));
    JudgeSeed::compile(seeds).unwrap();

    let twice = format!("{RULE}{RULE}");
    let e = JudgeSeed::merge(&[base(), named("more", &[("rules.yaml", &twice)])]).unwrap_err();
    assert_eq!(
        e,
        "rule \"mine\" is written twice: more/rules.yaml: item 1 (id \"mine\"), \
         and more/rules.yaml: item 2 (id \"mine\")"
    );
    let e = JudgeSeed::merge(&[base(), named("more", &[("rules.yaml", "- id: [")])]).unwrap_err();
    assert!(e.starts_with("more/rules.yaml: "), "{e}");
    let vendor = "- id: v-x\n  vendor: x\n  means: blocked\n  when: [status: 200]\n";
    let e = JudgeSeed::merge(&[base(), named("more", &[("rules.yaml", vendor)])]).unwrap_err();
    assert!(
        e.starts_with("more/rules.yaml: item 1 (id \"v-x\"): vendor `x` is declared in no"),
        "{e}"
    );
    let e = JudgeSeed::merge(&[named("more", &[])]).unwrap_err();
    assert!(e.starts_with("the sets hold no item"), "{e}");
}

#[test]
fn a_sets_interception_adds_block_items() {
    let block = "block:\n- id: mine\n  rule: '||mine.example^$script'\n  why: a test\n";
    let seeds =
        JudgeSeed::merge(&[base(), named("more", &[("interception.yaml", block)])]).unwrap();
    assert!(seeds.interception.block.iter().any(|i| i.id == "mine"));
    JudgeSeed::compile(seeds).unwrap();
}
