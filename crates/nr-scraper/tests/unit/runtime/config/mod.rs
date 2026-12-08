use super::*;

fn kind() -> ScraperKind {
    ScraperKind::parse("light-a").unwrap()
}

fn machine() -> Machine {
    Machine::of(16 << 30, 8)
}

fn load(text: &str) -> anyhow::Result<RuntimeConfig> {
    let file = ConfigFile::from_text("config.yaml", text);
    RuntimeConfig::of(
        &file,
        file.infra()?,
        kind(),
        &machine(),
        &machine().sampler().unwrap(),
    )
}

#[tokio::test]
async fn example_file_parses() {
    let file = ConfigFile::from_text(
        "config.example.yaml",
        include_str!("../../../../../../config.example.yaml"),
    );
    RuntimeConfig::of(
        &file,
        file.infra().unwrap(),
        kind(),
        &machine(),
        &machine().sampler().unwrap(),
    )
    .unwrap();
    LightConfig::load(&file).unwrap();
}

#[tokio::test]
async fn defaults_are_the_assemblys() {
    let a = load("").unwrap();
    assert_eq!(a.scraper, kind());
    assert!(a.instance.starts_with("scraper-light-a-"), "{}", a.instance);
    assert_eq!(a.service(), "scraper-light-a");
    assert_eq!(a.memory_share, machine::SHARE);
    assert_eq!(
        a.sizes.held,
        machine::Holdings::of(&machine(), machine::SHARE.get())
    );
    assert_eq!(a.sizes.heavy.room, 32);
}

#[tokio::test]
async fn the_memory_share_is_more_than_0_and_at_most_1() {
    for refused in ["0", "1.5"] {
        let err = load(&format!("scraper:\n  memory_share: {refused}\n")).unwrap_err();
        assert!(err.to_string().contains("more than 0"), "{err}");
    }
    assert_eq!(
        load("scraper:\n  memory_share: 0.5\n")
            .unwrap()
            .memory_share
            .get(),
        0.5
    );
}
