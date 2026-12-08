use serde::Deserialize;

use super::infra;
use super::*;
use crate::lifecycle::LogFormat;

const EXAMPLE: &str = include_str!("../../../../../config.example.yaml");

/// A section type as a crate would define one.
#[derive(Debug, Default, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
struct Gateway {
    addr: Option<String>,
    allow_private_hosts: bool,
}

impl Section for Gateway {
    const NAME: &'static str = "gateway";
}

/// An adaptor's section: no defaults.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Adaptor {
    #[expect(
        dead_code,
        reason = "a section with a key to read; the test reads only that it loads"
    )]
    endpoint: String,
}

impl Section for Adaptor {
    const NAME: &'static str = "adaptor_a";
}

fn file(text: &str) -> ConfigFile {
    ConfigFile::from_text("config.yaml", text)
}

#[test]
fn example_file_parses() {
    let f = ConfigFile::from_text("config.example.yaml", EXAMPLE);
    let infra = f.infra().unwrap();
    assert_eq!(infra.valkey_url, "redis://127.0.0.1:6379");
    assert!(infra.postgres_url.is_some());
    // The example lists every infrastructure key, set or commented out.
    for key in infra::KEYS {
        let listed = EXAMPLE.lines().any(|line| {
            let line = line.strip_prefix("# ").unwrap_or(line);
            line.starts_with(&format!("{key}:"))
        });
        assert!(listed, "example lacks `{key}`");
    }
}

#[test]
fn defaults_apply_to_absent_keys() {
    for text in ["", "# nothing\n", "gateway: {}\n"] {
        let infra = file(text).infra().unwrap();
        assert_eq!(infra.valkey_url, "redis://127.0.0.1:6379");
        assert_eq!(infra.planner_url, "http://127.0.0.1:8090");
        assert_eq!(infra.worker_url, "http://127.0.0.1:8092");
        assert_eq!(infra.postgres_url, None);
        assert_eq!(infra.log_format, LogFormat::Text);
        assert_eq!(file(text).section::<Gateway>().unwrap(), Gateway::default());
    }
    let infra = file("log_format: json\n").infra().unwrap();
    assert_eq!(infra.log_format, LogFormat::Json);
}

#[test]
fn reads_only_the_section_asked_for_and_records_it() {
    let f = file(
        "gateway:\n  allow_private_hosts: true\nplanner:\n  anything: [1, 2]\nsomeone_elses: x\n",
    );
    assert!(f.section::<Gateway>().unwrap().allow_private_hosts);
    assert!(f.optional_section::<Adaptor>().unwrap().is_none());
    f.infra().unwrap();
    let mut read: Vec<&str> = infra::KEYS.to_vec();
    read.extend(["adaptor_a", "gateway"]);
    read.sort_unstable();
    assert_eq!(f.read_keys(), read);
    assert_eq!(
        f.top_level_keys().unwrap(),
        vec!["gateway", "planner", "someone_elses"]
    );
    assert!(!f.checking());
    f.checked().unwrap();
}

/// What `--check-config` builds on, for two binaries reading one file.
#[test]
fn the_check_finds_a_typo_in_a_section_and_a_key_no_binary_reads() {
    let text =
        "valkey_url: redis://x\ngateway:\n  allow_private_hosts: true\ndrivr_a:\n  endpoint: e\n";
    let first = file(text);
    first.infra().unwrap();
    first.section::<Gateway>().unwrap();
    let second = file(text);
    second.infra().unwrap();
    assert!(second.optional_section::<Adaptor>().unwrap().is_none());
    let read: Vec<&str> = first
        .read_keys()
        .into_iter()
        .chain(second.read_keys())
        .collect();
    let unclaimed: Vec<String> = first
        .top_level_keys()
        .unwrap()
        .into_iter()
        .filter(|k| !read.contains(&k.as_str()))
        .collect();
    assert_eq!(unclaimed, vec!["drivr_a"]);

    let typo = file("gateway:\n  allow_privat_hosts: true\n");
    let err = typo.section::<Gateway>().unwrap_err().to_string();
    assert!(err.contains("allow_privat_hosts"), "{err}");
}

#[test]
fn unknown_keys_inside_a_section_read_are_rejected() {
    // A top-level key no binary reads is skipped by each one.
    file("gatway: {}\n").section::<Gateway>().unwrap();
    file("valkey_ur: redis://x\n").infra().unwrap();
    let err = file("gateway:\n  allow_private_host: true\n")
        .section::<Gateway>()
        .unwrap_err()
        .to_string();
    assert!(err.contains("allow_private_host"), "{err}");
    let err = file("valkey_url: a\nvalkey_url: b\n").infra().unwrap_err();
    assert!(err.to_string().contains("valkey_url"), "{err}");
}

#[test]
fn required_values_are_named() {
    let f = file("adaptor_a: {}\n");
    let err = f.optional_section::<Adaptor>().unwrap_err().to_string();
    assert!(err.contains("endpoint"), "{err}");
    let err = file("").required_section::<Adaptor>().unwrap_err();
    assert_eq!(
        err.to_string(),
        "config.yaml: section `adaptor_a` is required"
    );
    let err = f
        .required(f.infra().unwrap().postgres_url, "postgres_url")
        .unwrap_err();
    assert_eq!(err.to_string(), "config.yaml: `postgres_url` is required");
}

#[test]
fn missing_or_malformed_file_names_it() {
    let path = std::env::temp_dir().join(format!(
        "nr-missing-{}.yaml",
        crate::time::Clock::Wall.new_id()
    ));
    let err = ConfigFile::read(&path).unwrap_err().to_string();
    assert!(
        err.starts_with(&format!("cannot read config file {}", path.display())),
        "{err}"
    );
    let err = file("gateway: [unclosed\n")
        .infra()
        .unwrap_err()
        .to_string();
    assert!(err.starts_with("config.yaml: "), "{err}");
    let err = file("- a\n- b\n").infra().unwrap_err().to_string();
    assert!(err.starts_with("config.yaml: "), "{err}");
}

#[test]
fn instance_ids_are_unique_per_process_start() {
    let (a, b) = (instance_id("worker"), instance_id("worker"));
    assert!(a.starts_with("worker-") && a != b);
}
