//! A service's command line: `[--check-config] [CONFIG]`, with `--help` and `--version`.

use std::path::PathBuf;

use clap::{CommandFactory, FromArgMatches, Parser};

use super::file::DEFAULT_PATH;

/// A nullreader service, configured by one YAML file.
#[derive(Debug, Parser)]
pub(super) struct Args {
    /// Load the config file, print the top-level keys this binary reads and those the file holds,
    /// and exit
    #[arg(long)]
    pub(super) check_config: bool,
    /// The config file
    #[arg(default_value = DEFAULT_PATH)]
    pub(super) config: PathBuf,
}

impl Args {
    /// This process's arguments, for the binary `name` at `version`.
    pub(super) fn of_process(name: &'static str, version: &'static str) -> Self {
        let matches = Self::command().name(name).version(version).get_matches();
        Self::from_arg_matches(&matches).unwrap_or_else(|err| err.exit())
    }
}
