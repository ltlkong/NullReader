//! How a service starts and stops: its one start, in one order ([`serve`], and [`started`] for a
//! start that loads its config itself), its logging ([`LogFormat`], [`init`]), and the token its
//! long-running loops select on, cancelled when the process is told to stop (SIGINT, SIGTERM).
//!
//! The order is the rule: the config is loaded whole first, so `--check-config` exits before
//! anything starts; logging starts next, so what the service builds is logged.

mod telemetry;

use std::future::Future;

use tokio_util::sync::CancellationToken;

use crate::config::{ConfigError, ConfigFile, InfraConfig};
use crate::machine::{Machine, ReadError};

pub use telemetry::{LogFormat, init};

/// A service's binary: the name its logs start under, and its command line's name and version.
#[derive(Debug, Clone, Copy)]
pub struct Service {
    /// The name its log lines start under (`gateway`).
    pub name: &'static str,
    /// Its binary's name, as `--help` shows it (`env!("CARGO_BIN_NAME")`).
    pub binary: &'static str,
    /// Its version, as `--version` shows it (`env!("CARGO_PKG_VERSION")`).
    pub version: &'static str,
}

/// Start `service`: the config file its command line names, the shared keys and the machine; its
/// own config (`load`); then [`started`]; then `run` until it stops.
///
/// # Errors
/// What `load` or `run` fail with, or the file, its shared keys or the machine not reading.
pub async fn serve<C, E, F>(
    service: Service,
    load: impl FnOnce(&ConfigFile, InfraConfig, &Machine) -> Result<C, E>,
    run: impl FnOnce(C, Machine) -> F,
) -> Result<(), E>
where
    F: Future<Output = Result<(), E>>,
    E: From<ConfigError> + From<ReadError>,
{
    let file = ConfigFile::from_args(service.binary, service.version)?;
    let infra = file.infra()?;
    let format = infra.log_format;
    let machine = Machine::read()?;
    let cfg = load(&file, infra, &machine)?;
    started(&file, service.name, format)?;
    run(cfg, machine).await
}

/// A binary has loaded the whole of its config from `file`: with `--check-config` it prints what it
/// read and exits here; else logging starts, its lines under `name`.
///
/// # Errors
/// [`ConfigError`] with `--check-config` when the file's top-level keys cannot be read.
///
/// # Panics
/// When logging cannot start ([`init`]).
pub fn started(file: &ConfigFile, name: &str, format: LogFormat) -> Result<(), ConfigError> {
    file.checked()?;
    init(name, format);
    Ok(())
}

/// Token cancelled on SIGINT/SIGTERM.
pub fn shutdown_token() -> CancellationToken {
    let token = CancellationToken::new();
    let trigger = token.clone();
    tokio::spawn(async move {
        wait_for_signal().await;
        tracing::info!("shutdown signal received");
        trigger.cancel();
    });
    token
}

async fn wait_for_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
