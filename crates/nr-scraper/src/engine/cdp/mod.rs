//! The CDP page both engines use, built on `cdp-pilot`.

pub(crate) mod agent;
mod context;
mod events;
mod intercept;
mod kind;
pub(crate) mod navigate;
mod page;
mod shot;
pub(crate) mod storage;
mod traffic;

pub(crate) use self::context::{ContextGuard, Room};
pub(crate) use self::intercept::Interceptor;
pub(crate) use self::page::{CdpPage, Side};
pub(crate) use self::traffic::Meter;

/// The isolated world's name.
pub(crate) const WORLD: &str = "nr";
