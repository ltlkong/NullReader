use nr_shared::config::ConfigFile;

use super::*;

fn load(text: &str) -> Result<Chrome, String> {
    super::load(&ConfigFile::from_text("config.yaml", text)).map_err(|err| err.to_string())
}

#[test]
fn example_file_parses() {
    let file = ConfigFile::from_text(
        "config.example.yaml",
        include_str!("../../../../../config.example.yaml"),
    );
    super::load(&file).unwrap();
}

#[tokio::test]
async fn source_is_required_and_defaults_apply() {
    let cfg = load(
        "chrome:
  executable: /opt/google/chrome/chrome\n",
    )
    .unwrap();
    let Source::Launch(executable) = &cfg.browser.source else {
        panic!("{:?}", cfg.browser.source)
    };
    assert_eq!(
        executable.path().await.unwrap(),
        PathBuf::from("/opt/google/chrome/chrome")
    );
    assert_eq!(cfg.browser.launch.launcher, None);
    assert_eq!(cfg.window, Window::sized(1366, 768));
    assert!(cfg.browser.launch.headless);

    let err = load("heavy: {}\n").unwrap_err();
    assert_eq!(err, "config.yaml: section `chrome` is required");
    let err = load(
        "chrome:
  headless: false\n",
    )
    .unwrap_err();
    assert!(
        err.contains("`cdp_url`") && err.contains("`executable`"),
        "{err}"
    );
    let err = load(
        "chrome:
  cdp_url: http://b:9222\n  executable: /x\n",
    )
    .unwrap_err();
    assert!(err.contains("only one"), "{err}");
    let err = load(
        "chrome:
  cdp_url: http://b:9222\n  window: big\n",
    )
    .unwrap_err();
    assert!(err.contains("WIDTHxHEIGHT"), "{err}");
}

#[test]
fn a_launcher_starts_a_launched_browser_only() {
    let cfg = load(
        "chrome:
  executable: /opt/google/chrome/chrome\n  \
         launcher: /usr/local/bin/run-browser\n",
    )
    .unwrap();
    assert_eq!(
        cfg.browser.launch.launcher,
        Some(PathBuf::from("/usr/local/bin/run-browser"))
    );
    let err = load(
        "chrome:
  cdp_url: http://b:9222\n  launcher: /x\n",
    )
    .unwrap_err();
    assert!(err.contains("`launcher`"), "{err}");
}

#[test]
fn unknown_keys_are_refused() {
    let err = load(
        "chrome:
  cdp_url: http://b:9222\n  headles: false\n",
    )
    .unwrap_err();
    assert!(err.contains("headles"), "{err}");
    // Keys of another build's section are not this one's.
    let err = load(
        "chrome:
  cdp_url: http://b:9222\n  build_seed: x\n",
    )
    .unwrap_err();
    assert!(err.contains("build_seed"), "{err}");
}

#[test]
fn debugger_address_requires_a_host_and_port() {
    let cfg = load("chrome:\n  cdp_address: renderer:9222\n").unwrap();
    assert!(matches!(cfg.browser.source, Source::Discover(ref addr) if addr == "renderer:9222"));

    let err = load("chrome:\n  cdp_address: http://renderer:9222\n").unwrap_err();
    assert!(err.contains("host and port"), "{err}");

    let err =
        load("chrome:\n  cdp_address: renderer:9222\n  cdp_url: ws://renderer:9222\n").unwrap_err();
    assert!(err.contains("only one"), "{err}");
}

/// The window is every page's, whichever way the browser is reached: one
/// reached at its address too.
#[test]
fn written_values_are_taken() {
    let cfg = load(
        "chrome:
  cdp_url: http://b:9222\n  headless: false\n  window: 1280x800\n",
    )
    .unwrap();
    assert!(matches!(cfg.browser.source, Source::Connect(ref url) if url == "http://b:9222"));
    assert!(!cfg.browser.launch.headless);
    assert_eq!(cfg.window, Window::sized(1280, 800));
}
