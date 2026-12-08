//! Where the registrations are kept, as an interface, and what is said to its followers.

use std::time::Duration;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use super::Registration;
use crate::model::ScraperStatus;
use crate::stores::{BusError, Hear};

/// What an instance says to the registry's followers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "said", rename_all = "snake_case")]
pub enum Said {
    /// Registered, or changed what the planner routes by: the whole registration.
    Up {
        /// The registration, whole.
        registration: Registration,
    },
    /// Still alive, with its status now (a scraper's).
    Beat {
        /// The instance's key ([`Registration::key`]).
        key: String,
        /// Its status now; none for a parser.
        #[serde(default)]
        status: Option<ScraperStatus>,
    },
    /// Withdrew at a clean stop.
    Down {
        /// The instance's key ([`Registration::key`]).
        key: String,
    },
}

/// A registration as stored, with how long it has left.
#[derive(Debug, Clone)]
pub struct Loaded {
    /// The registration as stored.
    pub registration: Registration,
    /// How long it has left before it expires.
    pub left: Duration,
}

/// Where the registrations are kept.
#[async_trait]
pub trait RegistryStore: Send + Sync + 'static {
    /// Keep `registration` under its key ([`Registration::key`]) for `life`, listed, and say
    /// `said`.
    async fn beat(
        &self,
        registration: &Registration,
        life: Duration,
        said: &Said,
    ) -> Result<(), BusError>;

    /// Drop the registration under `key` and say it went down.
    async fn withdraw(&self, key: &str) -> Result<(), BusError>;

    /// Every live registration, by key, with how long each has left.
    async fn load(&self) -> Result<Vec<(String, Loaded)>, BusError>;

    /// The registration under `key`, if it is still there.
    async fn load_one(&self, key: &str) -> Result<Option<Loaded>, BusError>;

    /// Tell `hear` what is said, in order, until `shutdown`.
    fn follow(&self, shutdown: CancellationToken, hear: Hear<Said>);
}
