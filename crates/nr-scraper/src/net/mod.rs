//! The engines' network pieces, each a local endpoint inside the scraper
//! process:
//!
//! * `relay`: the light renderer's proxy, which answers every request of a
//!   rendered page through the step's HTTP session
//! * `forward`: the heavy browser's proxy forwarders, which add an
//!   upstream proxy's credentials so the browser never holds them
//! * `capture`: an HTTPS endpoint that records what a client puts on the
//!   wire (the heavy engine measures its browser with it)
//! * `accept`: the one accept loop each of them takes its connections by

pub mod accept;
pub mod capture;
pub(crate) mod forward;
pub(crate) mod relay;
