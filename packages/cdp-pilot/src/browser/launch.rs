//! Starting a browser as a child process, and closing it.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{Child, ChildStderr, Command};

use super::{Browser, Settings};
use crate::error::{Error, Result, chain};
use crate::helpers::AbortOnDrop;

/// A browser that has not printed its DevTools address by then is not starting.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(20);

/// A browser asked to close that has not exited by then is killed.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

/// Reaching a browser to ask it to close: one that does not answer by then cannot be asked.
const CLOSE_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Lines of the browser's output kept to explain a failed start.
const STDERR_TAIL: usize = 20;

/// The prefix of a profile made for one start.
const PROFILE_PREFIX: &str = "browser-profile-";

/// How to start a browser.
#[derive(Debug, Clone)]
pub struct Launch {
    /// The browser's executable.
    pub executable: PathBuf,
    /// A program the browser is started through, given the executable and then the switches.
    pub launcher: Option<PathBuf>,
    /// The browser's switches, in order, after this package's two.
    pub switches: Vec<String>,
    /// The browser's whole environment: nothing else of the caller's is passed on.
    pub environment: Vec<(OsString, OsString)>,
}

/// The switches this package adds, before the caller's.
fn switches(launch: &Launch, profile: &Path) -> Vec<String> {
    let mut all = Vec::with_capacity(launch.switches.len() + 2);
    all.push("--remote-debugging-port=0".to_string());
    all.push(format!("--user-data-dir={}", profile.display()));
    all.extend(launch.switches.iter().cloned());
    all
}

/// The program started and its arguments.
fn command(
    launcher: Option<&Path>,
    executable: &Path,
    switches: Vec<String>,
) -> (PathBuf, Vec<OsString>) {
    let switches = switches.into_iter().map(OsString::from);
    match launcher {
        Some(launcher) => (
            launcher.to_path_buf(),
            std::iter::once(executable.as_os_str().to_os_string())
                .chain(switches)
                .collect(),
        ),
        None => (executable.to_path_buf(), switches.collect()),
    }
}

/// The DevTools WebSocket address in a line of the browser's stderr.
fn devtools_url(line: &str) -> Option<&str> {
    let url = line.strip_prefix("DevTools listening on ")?.trim();
    (url.starts_with("ws://") && url.contains("/devtools/browser/")).then_some(url)
}

/// A started browser process, with a fresh profile of its own.
pub struct Process {
    child: Child,
    /// Its DevTools WebSocket address.
    devtools: String,
    _stderr: AbortOnDrop<()>,
    profile: TempDir,
}

impl std::fmt::Debug for Process {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Process")
            .field("child", &self.child)
            .field("devtools", &self.devtools)
            .field("profile", &self.profile)
            .finish_non_exhaustive()
    }
}

impl Process {
    /// Start the browser `launch` describes, once it prints its DevTools address.
    ///
    /// # Errors
    /// [`Error::Launch`] when the profile cannot be made, the program cannot start, the browser
    /// exits early, or no DevTools address appears within 20 s.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use std::path::PathBuf;
    ///
    /// use cdp_pilot::{Browser, Build, LaunchSettings, Process, Settings};
    ///
    /// # async fn example() -> cdp_pilot::Result<()> {
    /// let settings = LaunchSettings {
    ///     launcher: None,
    ///     headless: true,
    ///     no_sandbox: false,
    ///     window: (1280, 839),
    /// };
    /// let launch = settings.launch(
    ///     &Build::with_switches(Vec::new()),
    ///     PathBuf::from("/usr/bin/chromium"),
    /// );
    /// let process = Process::start(&launch).await?;
    /// let browser = Browser::connect(process.devtools_url(), Settings::default()).await?;
    /// // ... contexts and pages on `browser` ...
    /// drop(browser);
    /// process.stop(Settings::default()).await;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn start(launch: &Launch) -> Result<Process> {
        let profile = tempfile::Builder::new()
            .prefix(PROFILE_PREFIX)
            .tempdir()
            .map_err(|e| Error::launch("browser profile", Some(e)))?;
        let (program, args) = command(
            launch.launcher.as_deref(),
            &launch.executable,
            switches(launch, profile.path()),
        );
        let mut child = Command::new(&program)
            .args(args)
            .env_clear()
            .envs(launch.environment.iter().cloned())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| Error::launch(format!("start {}", program.display()), Some(e)))?;
        let mut lines = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();
        let mut tail = Vec::new();
        let url = match tokio::time::timeout(LAUNCH_TIMEOUT, read_url(&mut lines, &mut tail)).await
        {
            Ok(Ok(Some(url))) => url,
            Ok(Ok(None)) => {
                let status = child
                    .wait()
                    .await
                    .map_err(|e| Error::launch("browser exited at start", Some(e)))?;
                return Err(Error::launch(
                    format!("browser exited at start ({status}): {}", tail.join(" | ")),
                    None,
                ));
            }
            Ok(Err(err)) => {
                return Err(Error::launch(
                    format!("browser output not read ({})", tail.join(" | ")),
                    Some(err),
                ));
            }
            Err(_) => {
                return Err(Error::launch(
                    format!(
                        "browser printed no DevTools address within {LAUNCH_TIMEOUT:?}: {}",
                        tail.join(" | ")
                    ),
                    None,
                ));
            }
        };
        // The browser's later output goes to the log.
        let stderr = tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::debug!(target: "browser", "{line}");
            }
        });
        tracing::info!(pid = child.id(), "browser started");
        Ok(Process {
            child,
            devtools: url,
            _stderr: AbortOnDrop(stderr),
            profile,
        })
    }

    /// Its DevTools WebSocket address, to [`Browser::connect`] to.
    pub fn devtools_url(&self) -> &str {
        &self.devtools
    }

    /// Close the browser and reap it, then remove its profile.
    pub async fn stop(mut self, settings: Settings) {
        let devtools = self.devtools.clone();
        match stop(
            &mut self.child,
            ask_to_close(&devtools, settings),
            CLOSE_TIMEOUT,
        )
        .await
        {
            Ended::Exited(status) => tracing::warn!(%status, "browser had exited"),
            Ended::Closed(status) => tracing::info!(%status, "browser closed"),
            Ended::Killed(status) => tracing::warn!(%status, "browser killed"),
            Ended::Unreaped(err) => {
                tracing::warn!(error = %chain(&err), "browser process not reaped");
            }
        }
    }
}

/// How a browser process ended.
#[derive(Debug)]
enum Ended {
    /// It had exited before it was asked to close.
    Exited(ExitStatus),
    /// It exited when asked to.
    Closed(ExitStatus),
    /// It could not be asked, or did not exit in time.
    Killed(ExitStatus),
    Unreaped(std::io::Error),
}

/// Ask `child` to close (`ask`) and wait up to `grace` for it to exit.
async fn stop(child: &mut Child, ask: impl Future<Output = Result<()>>, grace: Duration) -> Ended {
    match child.try_wait() {
        Ok(Some(status)) => return Ended::Exited(status),
        Ok(None) => {}
        Err(err) => return Ended::Unreaped(err),
    }
    match ask.await {
        Ok(()) => match tokio::time::timeout(grace, child.wait()).await {
            Ok(Ok(status)) => return Ended::Closed(status),
            Ok(Err(err)) => return Ended::Unreaped(err),
            Err(_) => tracing::warn!(?grace, "browser asked to close has not exited"),
        },
        Err(err) => tracing::warn!(error = %chain(&err), "browser cannot be asked to close"),
    }
    if let Err(err) = child.start_kill() {
        tracing::debug!(error = %chain(&err), "browser process already gone");
    }
    match child.wait().await {
        Ok(status) => Ended::Killed(status),
        Err(err) => Ended::Unreaped(err),
    }
}

/// Send `Browser.close` to the browser at `devtools`.
async fn ask_to_close(devtools: &str, settings: Settings) -> Result<()> {
    let browser = tokio::time::timeout(CLOSE_CONNECT_TIMEOUT, Browser::connect(devtools, settings))
        .await
        .map_err(|_| Error::Timeout)??;
    if let Err(err) = browser.close().await {
        tracing::debug!(error = %chain(&err), "Browser.close sent; no answer");
    }
    Ok(())
}

async fn read_url(
    lines: &mut Lines<BufReader<ChildStderr>>,
    tail: &mut Vec<String>,
) -> std::io::Result<Option<String>> {
    while let Some(line) = lines.next_line().await? {
        if let Some(url) = devtools_url(&line) {
            return Ok(Some(url.to_string()));
        }
        if tail.len() == STDERR_TAIL {
            tail.remove(0);
        }
        tail.push(line);
    }
    Ok(None)
}

#[cfg(test)]
#[path = "../../tests/unit/browser/launch.rs"]
mod tests;
