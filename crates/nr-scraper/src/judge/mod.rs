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
mod page;
mod ready;
mod reply;
mod requests;
pub mod seed;
pub mod tree;

pub use self::compile::{Compiled, Probe, RuleError, SeedError, check_rule};
pub use self::facts::{Frames, Loaders, Measurements, OWN_REQUESTS, OwnRequest, Probed};
pub use self::inspect::Inspector;
pub use self::judging::judgement::{Held, Judgement, Judging, Look, Reply, Unjudged};
pub use self::judging::{Judge, Judged, Limits};
pub use self::page::Drawing;
pub use self::ready::{
    Activity, Counted, KEPT_NAVIGATING, Loading, MOST_REDIRECTS, OpenData, Readiness, Runs, Sent,
};
pub use self::requests::{
    BlockLists, Destination, Ended, Interception, ListParts, Listing, MayName, Refused, RequestKind,
};
pub use self::seed::{Check, DocumentKind, Passes, Rule};
