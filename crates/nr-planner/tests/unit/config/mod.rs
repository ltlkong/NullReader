use nr_shared::model::ScraperKind;

use super::*;

/// The Postgres address every test file gives: the planner requires it.
const POSTGRES: &str = "postgres_url: postgres://u:p@db/x\n";

/// The `planner.formats` and `planner.files_kind` keys every test file gives.
const PARENT_KEYS: &str = "  formats:\n    links: page-links\n    sitemap: site-files\n    selected: page-values\n  files_kind: file-reader\n";

/// `text`, its `planner` section given the parent keys, after the Postgres address.
fn load(text: &str) -> anyhow::Result<Config> {
    let text = match text.find("planner:\n") {
        Some(at) => {
            let after = at + "planner:\n".len();
            format!("{}{PARENT_KEYS}{}", &text[..after], &text[after..])
        }
        None => format!("{text}planner:\n{PARENT_KEYS}"),
    };
    let file = ConfigFile::from_text("config.yaml", format!("{POSTGRES}{text}"));
    Config::load(&file, file.infra()?, &machine())
}

/// The machine every test file is sized for.
fn machine() -> Machine {
    Machine::of(16 << 30, 8)
}

#[tokio::test]
async fn example_file_parses() {
    let file = ConfigFile::from_text(
        "config.example.yaml",
        include_str!("../../../../../config.example.yaml"),
    );
    Config::load(&file, file.infra().unwrap(), &machine()).unwrap();
}

#[tokio::test]
async fn defaults_apply_per_key() {
    let cfg = load("proxies:\n  site_limit: 5\n").unwrap();
    assert_eq!(cfg.proxies.site_limit, 5);
    assert!(cfg.proxies.use_local);
    assert_eq!(cfg.memory_share, machine::SHARE);
    assert_eq!(cfg.held, Holdings::of(&machine(), machine::SHARE.get()));
    assert_eq!(
        cfg.pg_connections,
        nr_shared::records::connections(&machine())
    );
    assert_eq!(cfg.tasks.current(), machine().cores(), "at the cores");
    assert_eq!(cfg.postgres_url, "postgres://u:p@db/x");
    assert_eq!(cfg.addr, "0.0.0.0:8090".parse().unwrap());
    assert!(!cfg.allow_private_hosts);
    assert_eq!(cfg.limits.deadlines, Deadlines::default());
    assert!(cfg.limits.default_formats.is_empty());
    assert_eq!(cfg.default_country, "US");
}

#[tokio::test]
async fn the_request_keys_are_read_from_the_planner_section() {
    let cfg = load(
        "planner:\n  allow_private_hosts: true\n  default_formats: [text-a]\n  default_country: ca\nproxies:\n  use_local: false\n",
    )
    .unwrap();
    assert_eq!(cfg.default_country, "CA", "upper case");
    assert!(!cfg.proxies.use_local);
    assert_eq!(
        cfg.limits.default_formats,
        vec![Format::from_static("text-a")]
    );
    assert!(cfg.allow_private_hosts);
}

#[tokio::test]
async fn rejects_bad_values_and_unknown_keys() {
    let err = load("planner:\n  memory_share: 0\n").unwrap_err();
    assert!(err.to_string().contains("more than 0"), "{err}");
    assert_eq!(load("").unwrap().memory_share, machine::SHARE);
    assert_eq!(
        load("planner:\n  memory_share: 0.5\n")
            .unwrap()
            .memory_share
            .get(),
        0.5
    );
    let err = load("proxies:\n  site_limt: 5\n").unwrap_err();
    assert!(err.to_string().contains("site_limt"), "{err}");
    let err = load("planner:\n  alow_private_hosts: true\n").unwrap_err();
    assert!(err.to_string().contains("alow_private_hosts"), "{err}");
    let err = load("planner:\n  default_country: Canada\n").unwrap_err();
    assert!(err.to_string().contains("default_country"), "{err}");
}

#[tokio::test]
async fn postgres_is_required() {
    let file = ConfigFile::from_text("config.yaml", format!("planner:\n{PARENT_KEYS}"));
    let err = Config::load(&file, file.infra().unwrap(), &machine()).unwrap_err();
    assert_eq!(err.to_string(), "config.yaml: `postgres_url` is required");
}

#[tokio::test]
async fn the_ladder_lists_kinds_across_classes_in_order() {
    let cfg = load("planner:\n  ladder: [light-a, heavy-b, heavy-a]\n").unwrap();
    let kinds: Vec<&str> = cfg.ladder.0.iter().map(ScraperKind::as_str).collect();
    assert_eq!(
        kinds,
        ["light-a", "heavy-b", "heavy-a"],
        "in the listed order"
    );
    assert!(
        load("").unwrap().ladder.0.is_empty(),
        "none listed: none serves"
    );
}

#[tokio::test]
async fn an_invalid_ladder_is_refused_with_what_is_wrong() {
    let err = load("planner:\n  ladder: [Heavy A]\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("scraper kind name `Heavy A`"), "{err}");
    let err = load("planner:\n  prefer:\n    heavy: [heavy-a]\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("prefer"), "no other key: {err}");
}

#[tokio::test]
async fn the_parent_keys_are_read_and_required() {
    let cfg = load("").unwrap();
    assert_eq!(cfg.formats.links, Format::from_static("page-links"));
    assert_eq!(cfg.formats.sitemap, Format::from_static("site-files"));
    assert_eq!(cfg.formats.selected, Format::from_static("page-values"));
    assert_eq!(cfg.files_kind, ScraperKind::from_static("file-reader"));

    let file = ConfigFile::from_text("config.yaml", format!("{POSTGRES}planner: {{}}\n"));
    let err = Config::load(&file, file.infra().unwrap(), &machine()).unwrap_err();
    assert!(
        err.to_string().contains("planner.formats is required"),
        "{err}"
    );
    let file = ConfigFile::from_text(
        "config.yaml",
        format!(
            "{POSTGRES}planner:\n  formats:\n    links: page-links\n    sitemap: site-files\n    selected: page-values\n"
        ),
    );
    let err = Config::load(&file, file.infra().unwrap(), &machine()).unwrap_err();
    assert!(
        err.to_string().contains("planner.files_kind is required"),
        "{err}"
    );

    // Each format is required, and none other is read.
    let file = ConfigFile::from_text(
        "config.yaml",
        format!(
            "{POSTGRES}planner:\n  formats:\n    links: page-links\n    selected: page-values\n  files_kind: file-reader\n"
        ),
    );
    let err = Config::load(&file, file.infra().unwrap(), &machine()).unwrap_err();
    assert!(err.to_string().contains("sitemap"), "{err}");
    let err = load("planner:\n  crawl_depth: 3\n").unwrap_err();
    assert!(err.to_string().contains("crawl_depth"), "{err}");
    let file = ConfigFile::from_text(
        "config.yaml",
        format!(
            "{POSTGRES}planner:\n  formats:\n    links: page-links\n    sitemap: site-files\n    selected: page-values\n    selecteds: other\n  files_kind: file-reader\n"
        ),
    );
    let err = Config::load(&file, file.infra().unwrap(), &machine()).unwrap_err();
    assert!(err.to_string().contains("selecteds"), "{err}");
}

#[tokio::test]
async fn the_time_each_type_of_task_is_given_is_read_within_its_bounds() {
    let given = load("").unwrap().limits.deadlines;
    assert_eq!(
        (
            given.scrape,
            given.crawl,
            given.map,
            given.search,
            given.batch
        ),
        (30_000, 1_800_000, 1_800_000, 120_000, 1_800_000)
    );
    let given = load("planner:\n  deadline_ms:\n    scrape: 45000\n    map: 3600000\n")
        .unwrap()
        .limits
        .deadlines;
    assert_eq!(
        (given.scrape, given.crawl, given.map),
        (45_000, 1_800_000, 3_600_000),
        "each key its own default"
    );
    for (key, ms) in [
        ("scrape", 999),
        ("crawl", 3_600_001),
        ("map", 0),
        ("batch", 3_600_001),
    ] {
        let err = load(&format!("planner:\n  deadline_ms:\n    {key}: {ms}\n")).unwrap_err();
        assert!(
            err.to_string().contains(&format!(
                "planner.deadline_ms.{key} must be between 1000 and 3600000 (got {ms})"
            )),
            "{err}"
        );
    }
    let err = load("planner:\n  deadline_ms:\n    scrapes: 45000\n").unwrap_err();
    assert!(err.to_string().contains("scrapes"), "{err}");
}

#[tokio::test]
async fn the_oldest_stored_page_is_bounded_by_how_long_results_are_kept() {
    let day_ms = 24 * 3_600_000;
    let cfg = load("").unwrap();
    assert_eq!(cfg.limits.default_max_age_ms, 0, "none by default");
    assert_eq!(cfg.limits.max_age_most_ms, 7 * day_ms, "results.keep_days");

    let cfg = load(&format!(
        "results:\n  keep_days: 2\nplanner:\n  default_max_age_ms: {}\n",
        2 * day_ms
    ))
    .unwrap();
    assert_eq!(cfg.limits.default_max_age_ms, 2 * day_ms);
    assert_eq!(cfg.limits.max_age_most_ms, 2 * day_ms);

    let err = load(&format!(
        "results:\n  keep_days: 2\nplanner:\n  default_max_age_ms: {}\n",
        2 * day_ms + 1
    ))
    .unwrap_err();
    assert!(
        err.to_string().contains("planner.default_max_age_ms"),
        "{err}"
    );
    let err = load("results:\n  keep_days: 0\n").unwrap_err();
    assert!(err.to_string().contains("results.keep_days"), "{err}");
}
