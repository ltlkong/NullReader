//! The judge: decides what a reply or page is by rules that are seed data ([`seed::merge`]), loaded
//! into Valkey by a worker and compiled and followed by scrapers.
//!
//! Of the rules that hold, a vendor-naming rule wins, then the strongest `means`, then the lowest id;
//! none holding means whole. Layers run cheapest first (reply, streaming-pass facts, document bytes,
//! parsed document) and a later one is consulted only when an open rule could still change the answer.
//! A page is whole only after the document ends.

mod compile;
mod facts;
mod inspect;
/// Judges for this crate's tests, as nr-testing gives them to others.
#[cfg(test)]
#[path = "../../tests/support/judge/judges.rs"]
pub mod judges;
mod judging;
pub mod outcome;
mod own;
mod page;
mod ready;
mod requests;
pub mod seed;
pub mod tree;

pub use self::compile::{Compiled, Probe, RuleError, SeedError, check_rule};
pub use self::facts::{Frames, Loaders, Measurements, Probed};
pub use self::inspect::Inspector;
pub use self::judging::{Held, Judge, Judged, Judgement, Judging, Limits, Look, Reply};
pub use self::outcome::Unjudged;
pub use self::own::{OWN_REQUESTS, OwnRequest};
pub use self::page::Drawing;
pub use self::ready::{
    Activity, Counted, KEPT_NAVIGATING, Loading, MOST_REDIRECTS, OpenData, Readiness, Runs, Sent,
};
pub use self::requests::{
    BlockList, BlockLists, Ended, Interception, ListParts, Listing, MayName, RequestKind,
};
pub(crate) use self::requests::{PageScripts, ReadBody};
pub use self::seed::{Check, DocumentKind, Passes, Rule};
