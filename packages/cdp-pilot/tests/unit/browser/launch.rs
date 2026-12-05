use super::*;

fn launch(switches: &[&str]) -> Launch {
    Launch {
        executable: "/opt/browser/browser".into(),
        launcher: None,
        switches: switches
            .iter()
            .map(std::string::ToString::to_string)
            .collect(),
        environment: Vec::new(),
    }
}

#[test]
fn the_package_adds_the_devtools_port_and_the_profile_and_nothing_else() {
    let switches = switches(&launch(&["--a", "--b=1"]), Path::new("/tmp/profile"));
    assert_eq!(
        switches,
        [
            "--remote-debugging-port=0",
            "--user-data-dir=/tmp/profile",
            "--a",
            "--b=1"
        ]
    );
}

#[test]
fn a_launcher_is_given_the_executable_then_the_switches() {
    let switches = vec!["--a".to_string(), "--b=1".to_string()];
    let browser = Path::new("/opt/browser/browser");
    assert_eq!(
        command(None, browser, switches.clone()),
        (browser.to_path_buf(), vec!["--a".into(), "--b=1".into()])
    );
    assert_eq!(
        command(
            Some(Path::new("/usr/local/bin/run-browser")),
            browser,
            switches
        ),
        (
            PathBuf::from("/usr/local/bin/run-browser"),
            vec![browser.as_os_str().into(), "--a".into(), "--b=1".into()]
        )
    );
}

fn child(script: &str) -> Child {
    Command::new("sh")
        .args(["-c", script])
        .stdin(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap()
}

#[tokio::test]
async fn a_browser_that_exits_when_asked_is_not_killed() {
    use tokio::io::AsyncWriteExt;
    let mut process = child("read _ && exit 0");
    let mut stdin = process.stdin.take().unwrap();
    let ask = async move {
        stdin
            .write_all(b"close\n")
            .await
            .map_err(|e| crate::Error::Other(e.to_string()))
    };
    match stop(&mut process, ask, Duration::from_secs(60)).await {
        Ended::Closed(status) => assert!(status.success(), "{status}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn one_that_does_not_exit_is_killed_after_the_grace() {
    use std::os::unix::process::ExitStatusExt;
    let mut process = child("sleep 600");
    let started = tokio::time::Instant::now();
    let ended = stop(&mut process, async { Ok(()) }, CLOSE_TIMEOUT).await;
    assert!(started.elapsed() >= CLOSE_TIMEOUT, "given its time");
    match ended {
        Ended::Killed(status) => assert_eq!(status.signal(), Some(9), "{status}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn one_that_cannot_be_asked_is_killed_at_once() {
    use std::os::unix::process::ExitStatusExt;
    let mut process = child("sleep 600");
    let started = tokio::time::Instant::now();
    let ended = stop(
        &mut process,
        async { Err(crate::Error::Other("refused".into())) },
        CLOSE_TIMEOUT,
    )
    .await;
    assert!(started.elapsed() < CLOSE_TIMEOUT, "not waited for");
    match ended {
        Ended::Killed(status) => assert_eq!(status.signal(), Some(9), "{status}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn one_that_died_is_only_reaped() {
    let mut process = child("exit 3");
    // It is gone before it is stopped (a browser that crashed).
    process.wait().await.unwrap();
    let asked = std::sync::atomic::AtomicBool::new(false);
    let ask = async {
        asked.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    };
    match stop(&mut process, ask, CLOSE_TIMEOUT).await {
        Ended::Exited(status) => assert_eq!(status.code(), Some(3)),
        other => panic!("{other:?}"),
    }
    assert!(!asked.into_inner(), "not asked to close");
}

#[test]
fn devtools_address() {
    assert_eq!(
        devtools_url("DevTools listening on ws://127.0.0.1:41235/devtools/browser/0b1c-2d\n"),
        Some("ws://127.0.0.1:41235/devtools/browser/0b1c-2d")
    );
    assert_eq!(devtools_url("[1:2:ERROR] something else"), None);
    assert_eq!(devtools_url("DevTools listening on http://x"), None);
}
