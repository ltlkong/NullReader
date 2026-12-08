use nr_shared::config::ConfigFile;

use super::*;

#[test]
fn example_file_parses() {
    // The example leaves the section commented out; uncommented, it parses.
    let example = include_str!("../../../../../../config.example.yaml");
    let section: String = example
        .lines()
        .skip_while(|line| *line != "# lightpanda:")
        .take_while(|line| !line.is_empty())
        .flat_map(|line| [line.strip_prefix("# ").unwrap_or(line), "\n"])
        .collect();
    assert!(!section.is_empty(), "example lacks `lightpanda`");
    let file = ConfigFile::from_text("config.example.yaml", &section);
    file.optional_section::<Config>().unwrap().unwrap();
}

#[test]
fn absent_section_disables_lightpanda() {
    let file = ConfigFile::from_text("config.yaml", "wreq: {}\n");
    assert!(file.optional_section::<Config>().unwrap().is_none());
    let file = ConfigFile::from_text(
        "config.yaml",
        "lightpanda:\n  cdp_url: ws://lightpanda:9222/\n",
    );
    let cfg = file.optional_section::<Config>().unwrap().unwrap();
    assert_eq!(cfg.cdp_url, "ws://lightpanda:9222/");
    let file = ConfigFile::from_text("config.yaml", "lightpanda: {}\n");
    let err = file.optional_section::<Config>().unwrap_err();
    assert!(err.to_string().contains("cdp_url"), "{err}");
}

#[test]
fn cdp_url_is_checked_as_the_file_loads() {
    let load = |url: &str| {
        let text = format!("lightpanda:\n  cdp_url: {url:?}\n");
        ConfigFile::from_text("config.yaml", &text)
            .optional_section::<Config>()
            .map(|cfg| cfg.unwrap().cdp_url)
    };
    assert_eq!(
        load("ws://lightpanda:9222/").unwrap(),
        "ws://lightpanda:9222/"
    );
    assert!(load("wss://lightpanda.internal/").is_ok());
    for bad in ["http://lightpanda:9222", "lightpanda:9222", "ws://", ""] {
        let err = load(bad).unwrap_err();
        assert!(err.to_string().contains("ws:// or wss://"), "{bad}: {err}");
    }
}
