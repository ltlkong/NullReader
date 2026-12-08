use super::*;

fn settings() -> LaunchSettings {
    LaunchSettings {
        launcher: None,
        headless: false,
        no_sandbox: false,
    }
}

/// A build with one switch of its own.
fn build() -> Build {
    Build::with_switches(vec!["--own=1".into()])
}

#[test]
fn the_whole_command_line() {
    assert_eq!(
        flags(&settings(), &build()),
        [
            "--no-startup-window",
            "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
            "--force-device-scale-factor=1",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-background-networking",
            "--disable-background-timer-throttling",
            "--disable-backgrounding-occluded-windows",
            "--disable-renderer-backgrounding",
            "--disable-dev-shm-usage",
            "--ignore-gpu-blocklist",
            "--disable-back-forward-cache",
            "--own=1",
        ]
    );
}

#[test]
fn a_build_gets_its_switches_and_none_of_anothers() {
    let flags = flags(&settings(), &build());
    let other = Build::with_switches(vec!["--other=1".into()]);
    let others = super::flags(&settings(), &other);
    assert!(!flags.iter().any(|f| f.contains("--other")));
    assert_eq!(flags.last().unwrap(), "--own=1", "the build's last");
    assert_eq!(flags.len(), others.len(), "one build switch for the other");
}

#[test]
fn headless_and_no_sandbox_add_only_their_switch() {
    let base = flags(&settings(), &build());
    let mut s = settings();
    s.headless = true;
    s.no_sandbox = true;
    let more = flags(&s, &build());
    let added: Vec<_> = more.iter().filter(|f| !base.contains(f)).collect();
    assert_eq!(added, ["--headless=new", "--no-sandbox"]);
}

#[test]
fn no_test_browser_switches() {
    let mut s = settings();
    s.headless = true;
    for flag in flags(&s, &build()) {
        for banned in [
            "enable-automation",
            "metrics-recording-only",
            "use-mock-keychain",
            "password-store",
            "disable-features",
            "disable-ipc-flooding-protection",
            "disable-popup-blocking",
            "hide-scrollbars",
            "mute-audio",
            "disable-setuid-sandbox",
        ] {
            assert!(!flag.contains(banned), "{flag}");
        }
    }
}

#[test]
fn only_allowed_variables_reach_the_browser() {
    let vars = [
        ("PATH", "/usr/bin"),
        ("HOME", "/home/user"),
        ("DISPLAY", ":99"),
        ("LANG", "C.UTF-8"),
        ("RUST_LOG", "debug"),
        ("AWS_SECRET_ACCESS_KEY", "secret"),
        ("display", "lowercase is another variable"),
    ]
    .map(|(k, v)| (OsString::from(k), OsString::from(v)));
    let kept: Vec<_> = environment(vars, &build())
        .into_iter()
        .map(|(k, _)| k.into_string().unwrap())
        .collect();
    assert_eq!(kept, ["PATH", "HOME", "DISPLAY", "LANG"]);
}

#[test]
fn a_builds_own_variables_reach_the_browser_over_the_callers() {
    let vars = [
        ("PATH", "/usr/bin"),
        ("FONTCONFIG_FILE", "/etc/fonts/fonts.conf"),
    ]
    .map(|(k, v)| (OsString::from(k), OsString::from(v)));
    let build = build()
        .with_variable("FONTCONFIG_FILE", "/etc/fonts/first.conf")
        .with_variable("FONTCONFIG_FILE", "/etc/fonts/own.conf")
        .with_variable("OWN_ONLY", "1");
    let given: Vec<_> = environment(vars, &build)
        .into_iter()
        .map(|(k, v)| (k.into_string().unwrap(), v.into_string().unwrap()))
        .collect();
    assert_eq!(
        given,
        [
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("FONTCONFIG_FILE".to_string(), "/etc/fonts/own.conf".to_string()),
            ("OWN_ONLY".to_string(), "1".to_string()),
        ]
    );
}

#[test]
fn the_process_is_given_the_configured_launcher() {
    let mut s = settings();
    s.launcher = Some("/usr/local/bin/run-browser".into());
    let launch = s.launch(&build(), "/opt/google/chrome/chrome".into());
    assert_eq!(
        launch.executable,
        PathBuf::from("/opt/google/chrome/chrome")
    );
    assert_eq!(launch.launcher, s.launcher);
    assert_eq!(launch.switches, flags(&s, &build()));
}
