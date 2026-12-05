//! How the heavy browser is reached or launched, and page limits.

use std::fmt::Debug;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use cdp_pilot::LaunchSettings;
use serde::Deserialize;

use super::ToolError;

/// How the browser is reached.
#[derive(Debug, Clone)]
pub enum Source {
    /// Already running browser: `http://host:9222` or a `ws://` debugger URL.
    Connect(String),
    /// Discover a remote debugger by resolving a `host:port` address.
    Discover(String),
    /// Launch the executable as a child process.
    Launch(Arc<dyn Executable>),
}

impl Source {
    /// Launch the executable at `path`.
    pub fn executable(path: impl Into<PathBuf>) -> Self {
        Self::Launch(Arc::new(path.into()))
    }
}

/// Where a launched browser's executable is: asked before every start.
#[async_trait]
pub trait Executable: Debug + Send + Sync + 'static {
    /// The path of the executable to launch now.
    ///
    /// # Errors
    /// [`ToolError`] when the adaptor has no executable to give, saying why.
    async fn path(&self) -> Result<PathBuf, ToolError>;
}

/// A configured path (the `executable` key).
#[async_trait]
impl Executable for PathBuf {
    async fn path(&self) -> Result<PathBuf, ToolError> {
        Ok(self.clone())
    }
}

/// How the engine reaches the browser, and how it starts one it launches.
#[derive(Debug, Clone)]
pub struct BrowserConfig {
    /// Where the browser is: reached, or launched.
    pub source: Source,
    /// How a launched browser is started ([`cdp_pilot::LaunchSettings`]).
    pub launch: LaunchSettings,
}

/// The browser's settings as written, each with its default, but for where
/// the browser is (which the section holding them says). Unknown keys are
/// refused by the section that holds them (`#[serde(flatten)]` into a
/// section type that denies unknown fields).
#[derive(Debug, Clone, Deserialize)]
#[serde(default)]
pub struct BrowserSettings {
    launcher: Option<PathBuf>,
    headless: bool,
    no_sandbox: bool,
    /// `WIDTHxHEIGHT`.
    window: String,
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            launcher: None,
            headless: true,
            no_sandbox: false,
            window: "1366x768".into(),
        }
    }
}

impl BrowserSettings {
    /// The configuration of the browser `source` reaches, with these settings.
    ///
    /// # Errors
    /// A message saying what is wrong.
    pub fn config(self, source: Source) -> Result<BrowserConfig, String> {
        if !matches!(source, Source::Launch(_)) && self.launcher.is_some() {
            return Err("`launcher` starts a launched browser: set `executable`".into());
        }
        let window = self
            .window
            .split_once('x')
            .and_then(|(w, h)| Some((w.trim().parse().ok()?, h.trim().parse().ok()?)))
            .ok_or_else(|| format!("invalid window {:?}, expected WIDTHxHEIGHT", self.window))?;
        Ok(BrowserConfig {
            source,
            launch: LaunchSettings {
                launcher: self.launcher,
                headless: self.headless,
                no_sandbox: self.no_sandbox,
                window,
            },
        })
    }
}
