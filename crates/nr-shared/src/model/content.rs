//! What a step's reply is: the kind of file a scraper stores it as.

use serde::{Deserialize, Serialize};

use super::Format;
use super::name::open_name;

open_name! {
    /// The kind of a step's file, as its reply is, as the scraper that fetched it tells it.
    ContentKind, "content kind"
}

/// A format the task asked for that its page could not be made into, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct NotMade {
    /// The format asked for.
    pub format: Format,
    /// Why it was not made, in words: what the reply was, and what was asked of it.
    pub why: String,
}
