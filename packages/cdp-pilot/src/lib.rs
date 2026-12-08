//! Drive a Chromium-family browser over the Chrome DevTools Protocol,
//! built on `chromey`, without changing the pages it drives.
//!
//! Rules every call keeps:
//!
//! * No `Runtime.enable`: pages can see an inspector reading the console.
//! * One isolated world per document for all scripts, never the main world or chromey's
//!   `evaluate`/element/input helpers (`tests/unit/lib/isolated_world.rs` checks this). The one
//!   exception, [`Page::add_page_script`], is only for non-browser renderers.
//! * Requests are the caller's: only registered patterns are paused, each answered exactly once.
//! * Navigation follows page events, done at the main frame's commit; no fixed waits.
//! * No browser-specific knowledge: callers pass the build ([`Build`]); missing commands fail as
//!   [`Error::Unsupported`].

mod browser;
mod context;
mod error;
mod helpers;
mod page;

#[cfg(test)]
#[path = "../tests/unit/lib/mod.rs"]
mod tests;

pub use browser::{
    Browser, Build, Capabilities, Connection, Connector, Launch, LaunchSettings, Link, Process,
    Settings, Version,
};
pub use context::{
    Context, ContextId, ContextOptions, Cookie, Permission, SameSite, SetCookie, Window,
};
pub use error::{Error, Result};
pub use page::{
    BrandVersion, Clip, Commit, CookieReader, CrossSiteFrames, Crossing, Crossings,
    DocumentResponses, ElementBox, FailReason, Geolocation, Interception, LocalStorage, Navigation,
    Page, PageEvent, PageEvents, Pattern, PauseHandler, Paused, Posts, PostsSent, ReplyBody,
    ResourceType, Response, ScreencastFrame, ScriptId, TargetCommand, UserAgent, UserAgentData,
};
