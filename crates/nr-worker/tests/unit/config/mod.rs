use super::*;

const STORE: &str = "{id: a, bucket: b, access_key: k, secret_key: s}";

fn machine() -> Machine {
    Machine::of(16 << 30, 8)
}

fn load(text: &str) -> anyhow::Result<Config> {
    let file = ConfigFile::from_text("config.yaml", text);
    Config::load(&file, file.infra()?, &machine())
}

#[test]
fn example_file_parses() {
    let file = ConfigFile::from_text(
        "config.example.yaml",
        include_str!("../../../../../config.example.yaml"),
    );
    let cfg = Config::load(&file, file.infra().unwrap(), &machine()).unwrap();
    assert!(!cfg.local_storages.is_empty());
    let kinds: Vec<&str> = cfg.seeds.keys().map(String::as_str).collect();
    assert_eq!(
        kinds,
        ["actions", "judge", "parser", "planner", "url-clean"]
    );
    assert_eq!(cfg.block_lists.len(), 4);
    assert_eq!(cfg.notice_lists.len(), 4);
    assert_eq!(
        cfg.pg_connections,
        nr_shared::records::connections(&machine())
    );
}

#[test]
fn seed_sets_are_named_and_ordered_per_kind() {
    let load = |seeds: &str| {
        load(&format!(
            "postgres_url: x\nworker:\n  seeds: {seeds}\n  stores:\n    local: [{STORE}]\n"
        ))
    };
    let judge = |sets: &str| load(&format!("{{judge: {sets}}}"));
    let cfg = judge("[{name: base, dir: ./a}, {name: more, dir: ./b}]").unwrap();
    let names: Vec<_> = cfg.seeds["judge"].iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["base", "more"]);
    assert_eq!(cfg.seeds["judge"][1].dir, PathBuf::from("./b"));
    assert!(!cfg.seeds.contains_key("actions"), "not named: not loaded");
    let err = judge("[]").unwrap_err().to_string();
    assert!(
        err.ends_with("worker.seeds.judge: must list at least one set"),
        "{err}"
    );
    let err = judge("[{name: a, dir: ./a}, {name: a, dir: ./b}]").unwrap_err();
    assert!(err.to_string().contains("written twice"), "{err}");
    let err = judge("[{name: A/b, dir: ./a}]").unwrap_err();
    assert!(err.to_string().contains("a-z, 0-9"), "{err}");
    // A bare directory has no name.
    assert!(judge("[./seed/scraper/judge]").is_err());
    // Any kind may be named: the worker knows none.
    let cfg = load("{rules: [{name: base, dir: ./a}]}").unwrap();
    assert_eq!(cfg.seeds["rules"][0].name, "base");
    let err = load("{Rules: [{name: base, dir: ./a}]}").unwrap_err();
    assert!(
        err.to_string()
            .ends_with("worker.seeds.Rules: a kind's name is 1-64 of a-z, 0-9, '-', '_'"),
        "{err}"
    );
}

#[test]
fn block_lists_are_https_addresses_each_written_once() {
    let load = |lists: &str| {
        load(&format!(
            "postgres_url: x\nworker:\n  block_lists: {lists}\n  stores:\n    local: [{STORE}]\n"
        ))
    };
    let none = load("[]").unwrap();
    assert!(none.block_lists.is_empty());
    let cfg = load("[https://lists.example/a.txt, https://lists.example/b.txt]").unwrap();
    assert_eq!(
        &*cfg.block_lists,
        ["https://lists.example/a.txt", "https://lists.example/b.txt"]
    );
    let err = load("[http://lists.example/a.txt]")
        .unwrap_err()
        .to_string();
    assert!(
        err.ends_with("worker.block_lists[0]: \"http://lists.example/a.txt\" is no https address"),
        "{err}"
    );
    let err = load("[not an address]").unwrap_err().to_string();
    assert!(
        err.ends_with("worker.block_lists[0]: \"not an address\" is no https address"),
        "{err}"
    );
    let err = load("[https://lists.example/a.txt, https://lists.example/a.txt]")
        .unwrap_err()
        .to_string();
    assert!(
        err.ends_with("worker.block_lists[1]: \"https://lists.example/a.txt\" is written twice"),
        "{err}"
    );
    // None written: the four the base names.
    let cfg = self::load(&format!(
        "postgres_url: x\nworker:\n  stores:\n    local: [{STORE}]\n"
    ))
    .unwrap();
    assert_eq!(cfg.block_lists.len(), 4);
}

#[test]
fn stores_are_required() {
    let err = load("postgres_url: x\n").unwrap_err();
    assert_eq!(err.to_string(), "config.yaml: section `worker` is required");
    let err = load("postgres_url: x\nworker:\n  addr: 0.0.0.0:1\n").unwrap_err();
    assert!(err.to_string().contains("stores"), "{err}");
    let err = load("postgres_url: x\nworker:\n  stores:\n    local: []\n").unwrap_err();
    assert_eq!(
        err.to_string(),
        "config.yaml: worker.stores.local must list at least one store"
    );
    let err =
        load("postgres_url: x\nworker:\n  stores:\n    local: [{id: a, bucket: b}]\n").unwrap_err();
    assert!(err.to_string().contains("access_key"), "{err}");
}

#[test]
fn results_are_kept_whole_days() {
    let worker = format!("worker:\n  stores:\n    local: [{STORE}]\n");
    let cfg = load(&format!(
        "postgres_url: x\nresults: {{keep_days: 2}}\n{worker}"
    ))
    .unwrap();
    assert_eq!(cfg.keep_results, Duration::from_hours(48));
    let err = load(&format!(
        "postgres_url: x\nresults: {{keep_days: 0}}\n{worker}"
    ))
    .unwrap_err();
    assert!(err.to_string().contains("keep_days"), "{err}");
    let err = load(&format!("postgres_url: x\nresults: {{keep: 2}}\n{worker}")).unwrap_err();
    assert!(err.to_string().contains("keep"), "{err}");
}

#[test]
fn the_notice_lists_are_https_addresses() {
    let worker = |lists: &str| {
        load(&format!(
            "postgres_url: x\nworker:\n  notice_lists: {lists}\n  stores:\n    local: [{STORE}]\n"
        ))
    };
    let cfg = worker("['https://lists.example/a.txt', 'https://lists.example/b.txt']").unwrap();
    assert_eq!(
        &*cfg.notice_lists,
        ["https://lists.example/a.txt", "https://lists.example/b.txt"]
    );
    assert!(worker("[]").unwrap().notice_lists.is_empty());
    let err = worker("['http://lists.example/a.txt']")
        .unwrap_err()
        .to_string();
    assert!(
        err.ends_with("worker.notice_lists[0]: \"http://lists.example/a.txt\" is no https address"),
        "{err}"
    );
    // None written: the four the base names.
    let cfg = load(&format!(
        "postgres_url: x\nworker:\n  stores:\n    local: [{STORE}]\n"
    ))
    .unwrap();
    assert_eq!(cfg.notice_lists.len(), 4);
}

#[test]
fn remote_store_is_read_when_present() {
    let cfg = load(&format!(
        "postgres_url: x\nworker:\n  stores:\n    local: [{STORE}]\n    remote: {{id: r, endpoint: 'http://s3:9000', bucket: b, access_key: k, secret_key: s}}\n"
    ))
    .unwrap();
    assert_eq!(
        cfg.remote_storage.unwrap().endpoint.as_deref(),
        Some("http://s3:9000")
    );
}

#[test]
fn the_seed_listings_are_a_1024th_of_the_memory() {
    let cfg = load(&format!(
        "postgres_url: x\nworker:\n  stores:\n    local: [{STORE}]\n"
    ))
    .unwrap();
    assert_eq!(cfg.seed_listings, 16 << 20);
}
