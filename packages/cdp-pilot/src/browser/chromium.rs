//! How a Chromium-family browser is started.

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;

use super::Launch;

/// A Chromium build as far as starting it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Build {
    switches: Vec<String>,
    /// Variables of the browser's environment the build sets itself, over the caller's.
    environment: Vec<(OsString, OsString)>,
}

impl Build {
    /// A build: exactly `switches` beyond those every start has.
    pub fn with_switches(switches: Vec<String>) -> Self {
        Self {
            switches,
            environment: Vec::new(),
        }
    }

    /// The build with `name` set to `value` in the browser's environment, in place of any value
    /// the caller's environment gives it.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::PathBuf;
    ///
    /// use cdp_pilot::{Build, LaunchSettings};
    ///
    /// let build = Build::with_switches(Vec::new())
    ///     .with_variable("FONTCONFIG_FILE", "/etc/fonts/other.conf");
    /// let settings = LaunchSettings {
    ///     launcher: None,
    ///     headless: true,
    ///     no_sandbox: false,
    /// };
    /// let launch = settings.launch(&build, PathBuf::from("/usr/bin/chromium"));
    /// assert!(launch.environment.iter().any(|(name, value)| {
    ///     name == "FONTCONFIG_FILE" && value == "/etc/fonts/other.conf"
    /// }));
    /// ```
    #[must_use]
    pub fn with_variable(mut self, name: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        let name = name.into();
        self.environment.retain(|(set, _)| *set != name);
        self.environment.push((name, value.into()));
        self
    }
}

/// How a Chromium-family browser is launched, but for which executable and which build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchSettings {
    /// A program the browser is started through, given the executable and then its switches.
    pub launcher: Option<PathBuf>,
    /// Started without a window.
    pub headless: bool,
    /// Started without the browser's sandbox.
    pub no_sandbox: bool,
}

/// Switches every start has, each for its reason.
const BASE_FLAGS: &[&str] = &[
    // No window before the first page: every page is opened by a step, in a context and a window
    // of its own, made with its bounds (`Context::new_window`).
    "--no-startup-window",
    // A page may not learn the machine's own address over WebRTC: nothing leaves but through the
    // proxy.
    "--force-webrtc-ip-handling-policy=disable_non_proxied_udp",
    "--force-device-scale-factor=1",
    // No first-run screens, no default-browser question, no extensions of the machine's.
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-extensions",
    // Pages that are not in front run at full pace: a tab works while another is looked at.
    "--disable-background-networking",
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-renderer-backgrounding",
    // Shared memory on disk: a container's /dev/shm is small.
    "--disable-dev-shm-usage",
    // WebGL on a machine with no GPU.
    "--ignore-gpu-blocklist",
    // No back/forward cache: a page parked on about:blank would keep the site's document whole in
    // it, renderer and frames included.
    "--disable-back-forward-cache",
];

/// What of the caller's environment the browser is given.
const ENVIRONMENT: &[&str] = &[
    "PATH",
    "HOME",
    "DISPLAY",
    "LANG",
    "LANGUAGE",
    "TZ",
    "TMPDIR",
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_CACHE_HOME",
    "FONTCONFIG_FILE",
    "FONTCONFIG_PATH",
];

/// Every switch the browser starts with beside the package's: every start's, then the build's.
fn flags(settings: &LaunchSettings, build: &Build) -> Vec<String> {
    let mut flags: Vec<String> = BASE_FLAGS
        .iter()
        .map(std::string::ToString::to_string)
        .collect();
    if settings.headless {
        flags.push("--headless=new".into());
    }
    if settings.no_sandbox {
        flags.push("--no-sandbox".into());
    }
    flags.extend(build.switches.iter().cloned());
    flags
}

/// The browser's environment: the allowed variables of `vars` (the caller's environment) but those
/// `build` sets, then `build`'s own.
fn environment(
    vars: impl IntoIterator<Item = (OsString, OsString)>,
    build: &Build,
) -> Vec<(OsString, OsString)> {
    vars.into_iter()
        .filter(|(name, _)| {
            ENVIRONMENT
                .iter()
                .any(|allowed| OsStr::new(allowed) == name)
                && !build.environment.iter().any(|(set, _)| set == name)
        })
        .chain(build.environment.iter().cloned())
        .collect()
}

impl LaunchSettings {
    /// How the build `build` at `executable` is started ([`super::Process::start`], with a fresh
    /// profile of its own).
    ///
    /// # Examples
    ///
    /// ```
    /// use std::path::PathBuf;
    ///
    /// use cdp_pilot::{Build, LaunchSettings};
    ///
    /// let settings = LaunchSettings {
    ///     launcher: None,
    ///     headless: true,
    ///     no_sandbox: false,
    /// };
    /// let build = Build::with_switches(vec!["--lang=en-US".to_string()]);
    /// let launch = settings.launch(&build, PathBuf::from("/usr/bin/chromium"));
    /// assert!(launch.switches.contains(&"--headless=new".to_string()));
    /// assert_eq!(launch.switches.last().map(String::as_str), Some("--lang=en-US"));
    /// ```
    pub fn launch(&self, build: &Build, executable: PathBuf) -> Launch {
        Launch {
            executable,
            launcher: self.launcher.clone(),
            switches: flags(self, build),
            environment: environment(std::env::vars_os(), build),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/browser/chromium.rs"]
mod tests;
