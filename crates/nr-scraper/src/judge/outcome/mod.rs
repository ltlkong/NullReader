//! What a step's attempt came to.
//!
//! Engines and adaptors only say what happened; what it comes to is decided here. Whom a failure is
//! held against follows from its reason, and a reason has one meaning.

mod network;
mod page;
mod reply;
mod unjudged;

pub use self::network::{NetError, network};
pub use self::reply::{Answer, Before, Replied, WentTo, delivered, judged_reason, went_to};
pub(crate) use self::reply::{is_proxy_generated, reply};
pub use self::unjudged::{Unjudged, unjudged};

/// What was in play for this attempt, which decides what a failure is.
#[derive(Debug, Clone, Copy, Default)]
pub struct Attempt {
    /// Traffic went through a proxy server (transport errors may be its).
    pub used_proxy: bool,
    /// A proxy seed chose the exit IP, including the `local` seed.
    pub exit_seed: bool,
    /// The step's session was applied, whole.
    pub used_session: bool,
    /// That session led to a whole page before: a refusal of it means it expired.
    pub session_proven: bool,
    /// The step is there for the page (a user's scrape), not a background step.
    pub for_page: bool,
}
