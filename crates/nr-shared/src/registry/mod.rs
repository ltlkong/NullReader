//! Service registry.

mod choice;
pub(crate) mod directory;
mod heartbeat;
mod held;
#[cfg(test)]
#[path = "../../tests/support/registry/memory.rs"]
mod memory;
mod store;

use serde::{Deserialize, Serialize};

pub use choice::{Ladder, Needs};
pub use directory::{RegisteredParser, Snapshot, WarmPage};
pub use heartbeat::{Always, Changes, Presence, spawn_heartbeat};
pub use held::Directory;
#[cfg(test)]
pub use memory::MemoryRegistryStore;
pub use store::{Loaded, RegistryStore, Said};

use crate::model::{ScraperKind, ScraperStatus};
use crate::producer::Declaration;

/// A live service instance and what it offers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "service", rename_all = "snake_case")]
pub enum Registration {
    /// A scraper instance.
    Scraper {
        /// The instance's id, new on every start ([`crate::config::instance_id`]).
        instance: String,
        /// The scraper kind it is (its class is in its declaration).
        #[serde(rename = "kind")]
        scraper: ScraperKind,
        /// What it accepts and outputs.
        declaration: Declaration,
        /// What it holds and runs now: its warm pages, its steps running and its room for them.
        #[serde(default)]
        status: ScraperStatus,
    },
    /// A parser instance.
    Parser {
        /// The instance's id, new on every start ([`crate::config::instance_id`]).
        instance: String,
        /// Parser type name, as the parser assembly names itself.
        parser: String,
        /// What it accepts and outputs.
        declaration: Declaration,
    },
}

impl Registration {
    /// A scraper's status.
    pub fn status(&self) -> Option<&ScraperStatus> {
        match self {
            Registration::Scraper { status, .. } => Some(status),
            Registration::Parser { .. } => None,
        }
    }

    /// Whether the planner routes to `other` as to this one (the same instance; see
    /// [`ScraperStatus::routes_as`]).
    fn routes_as(&self, other: &Registration) -> bool {
        match (self.status(), other.status()) {
            (Some(a), Some(b)) => a.routes_as(b),
            (None, None) => true,
            _ => false,
        }
    }

    /// The instance's key in the registry: `scraper:<kind>:<instance>` or
    /// `parser:<type>:<instance>`.
    pub fn key(&self) -> String {
        match self {
            Registration::Scraper {
                instance,
                scraper: kind,
                ..
            } => {
                format!("scraper:{kind}:{instance}")
            }
            Registration::Parser {
                instance, parser, ..
            } => format!("parser:{parser}:{instance}"),
        }
    }
}
