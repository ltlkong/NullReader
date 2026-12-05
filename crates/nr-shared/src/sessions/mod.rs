//! The session pool: sessions kept per site, several each, behind one interface ([`HeldSessions`]).

mod held;
#[cfg(test)]
#[path = "../../tests/support/sessions/memory.rs"]
mod memory;
mod model;
mod pick;
mod store;

#[cfg(test)]
#[path = "../../tests/live/sessions/mod.rs"]
mod live;

use crate::time::DAY_MS;

pub use held::{HeldSessions, SiteView};
#[cfg(test)]
pub use memory::MemorySessionStore;
pub use model::{KnownLifetime, PooledSession, SiteSessions};
pub use pick::{Ask, LeftOut, Picked, of_country};
pub use store::{Change, SessionStore};

/// The longest a session's bundle is kept in storage (ms), whatever the step that captured it asks.
pub const KEPT_AT_MOST_MS: u64 = 7 * DAY_MS;
/// The shortest a session's bundle is kept in storage (ms), whatever the step that captured it
/// asks.
pub const KEPT_AT_LEAST_MS: u64 = 60_000;
