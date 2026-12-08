use nr_shared::config::ConfigFile;

use super::*;

#[test]
fn example_file_parses() {
    // The example leaves the section commented out; uncommented, it parses.
    let example = include_str!("../../../../../../config.example.yaml");
    let section: String = example
        .lines()
        .skip_while(|line| *line != "# moli:")
        .take_while(|line| !line.is_empty())
        .flat_map(|line| [line.strip_prefix("# ").unwrap_or(line), "\n"])
        .collect();
    assert!(!section.is_empty(), "example lacks `moli`");
    let file = ConfigFile::from_text("config.example.yaml", &section);
    file.optional_section::<Config>().unwrap().unwrap();
}

#[test]
fn absent_section_disables_moli() {
    let file = ConfigFile::from_text("config.yaml", "wreq: {}\n");
    assert!(file.optional_section::<Config>().unwrap().is_none());
    let file = ConfigFile::from_text("config.yaml", "moli:\n  cdp_url: http://moli:9222\n");
    let cfg = file.optional_section::<Config>().unwrap().unwrap();
    assert_eq!(cfg.cdp_url, "http://moli:9222");
    let file = ConfigFile::from_text("config.yaml", "moli: {}\n");
    let err = file.optional_section::<Config>().unwrap_err();
    assert!(err.to_string().contains("cdp_url"), "{err}");
}

#[test]
fn cdp_url_is_checked_as_the_file_loads() {
    let load = |url: &str| {
        let text = format!("moli:\n  cdp_url: {url:?}\n");
        ConfigFile::from_text("config.yaml", &text)
            .optional_section::<Config>()
            .map(|cfg| cfg.unwrap().cdp_url)
    };
    assert_eq!(load("http://moli:9222").unwrap(), "http://moli:9222");
    for good in [
        "https://moli.internal/",
        "ws://moli:9222/devtools/browser/a",
        "wss://moli/",
    ] {
        assert!(load(good).is_ok(), "{good}");
    }
    for bad in ["moli:9222", "ftp://moli:9222", "http://", ""] {
        let err = load(bad).unwrap_err();
        assert!(
            err.to_string().contains("http(s):// or ws(s)://"),
            "{bad}: {err}"
        );
    }
}
