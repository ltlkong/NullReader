use super::*;

fn machine() -> Machine {
    Machine::of(16 << 30, 8)
}

fn load(text: &str) -> anyhow::Result<Config> {
    let file = ConfigFile::from_text("config.yaml", text);
    Config::load(&file, file.infra()?, &machine())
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
async fn parses_at_once_start_at_the_cores() {
    assert_eq!(load("").unwrap().parses.current(), machine().cores());
}

#[tokio::test]
async fn postgres_is_not_required() {
    load("valkey_url: redis://v:6379\n").unwrap();
}
