//! Where the pool's sessions are stored, as an interface.

use async_trait::async_trait;
use tokio_util::sync::CancellationToken;

use super::model::{KnownLifetime, PooledSession, SiteSessions};
use crate::bus::{BusError, Hear};

/// A change of what the store holds under one origin.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// A session was added.
    Added {
        /// The origin it is under.
        origin: String,
        /// The session as written, with its exit.
        session: Box<PooledSession>,
    },
    /// A session got a user a whole page (`SessionRef::proven`).
    Proven {
        /// The origin it is under.
        origin: String,
        /// The storage key of its bundle.
        storage_key: String,
    },
    /// A session left the origin.
    Removed {
        /// The origin it was under.
        origin: String,
        /// The storage key of its bundle.
        storage_key: String,
    },
    /// The origin's measured lifetime for the tasks of a country was set, or is no longer known.
    Lifetime {
        /// The origin it is of.
        origin: String,
        /// The country it is for (ISO code, upper case).
        country: String,
        /// The lifetime set; `None`: it is no longer known.
        lifetime: Option<KnownLifetime>,
    },
}

/// Where the pool's sessions and the sites' measured lifetimes are kept, by origin
/// (`scheme://host[:port]`).
#[async_trait]
pub trait SessionStore: Send + Sync {
    /// What is stored under `origin`.
    async fn read(&self, origin: &str) -> Result<SiteSessions, BusError>;

    /// Add `session`, with its exit, under `origin`, until it ends ([`PooledSession::ends_at_ms`]).
    async fn add(
        &self,
        origin: &str,
        session: &PooledSession,
        replaces: Option<&str>,
    ) -> Result<(), BusError>;

    /// The session no longer works: it leaves `origin`.
    async fn discard(&self, origin: &str, storage_key: &str) -> Result<(), BusError>;

    /// The session got a user a whole page (`SessionRef::proven`).
    async fn prove(&self, origin: &str, storage_key: &str) -> Result<(), BusError>;

    /// The seed is gone, or goes out elsewhere: every session captured through it leaves.
    async fn exit_gone(&self, seed_id: &str) -> Result<usize, BusError>;

    /// Set, or forget, how long the sessions of `origin` live for the tasks of `country` (ISO code,
    /// upper case).
    async fn set_lifetime(
        &self,
        origin: &str,
        country: &str,
        lifetime: Option<KnownLifetime>,
    ) -> Result<(), BusError>;

    /// Tell `hear` every change, in order, until `shutdown`.
    fn follow(&self, shutdown: CancellationToken, hear: Hear<Change>);
}
