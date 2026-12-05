//! What the judge (`nr_scraper::judge`) says a page is, as it crosses a service boundary.

use serde::{Deserialize, Serialize};

use super::Refusal;
use super::name::open_name;

/// What a page is when a rule holds, strongest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "snake_case")]
pub enum Means {
    /// A check to pass (a challenge, a captcha...).
    Challenged,
    /// The address the visitor came from turned away: the exit's, not the visitor's.
    AddressDenied,
    /// Turned away, with nothing to pass.
    Blocked,
    /// Turned away for its traffic.
    RateLimited,
    /// A status that withholds the page.
    Refused,
    /// The site says the address does not exist (404, 410).
    NotFound,
    /// A deeper address answered with the site's home page.
    SentHome,
    /// The site's own error page.
    Error,
    /// The page's content is not all there (a JavaScript shell...).
    Incomplete,
}

impl Means {
    /// Every case, strongest first.
    pub const ALL: [Means; 9] = [
        Means::Challenged,
        Means::AddressDenied,
        Means::Blocked,
        Means::RateLimited,
        Means::Refused,
        Means::NotFound,
        Means::SentHome,
        Means::Error,
        Means::Incomplete,
    ];

    /// The name as written (`rate_limited`).
    pub fn as_str(self) -> &'static str {
        match self {
            Means::Challenged => "challenged",
            Means::AddressDenied => "address_denied",
            Means::Blocked => "blocked",
            Means::RateLimited => "rate_limited",
            Means::Refused => "refused",
            Means::NotFound => "not_found",
            Means::SentHome => "sent_home",
            Means::Error => "error",
            Means::Incomplete => "incomplete",
        }
    }
}

open_name! {
    /// The kind of check a challenge is, by how it behaves and what it asks of a visitor.
    CheckId, "check"
}

/// What the judge judged the page a step received.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    /// What the page is by the deciding rule; absent when no rule held and the page is whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub means: Option<Means>,
    /// The deciding rule's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    /// The vendor the reply came through, when a rule that held named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vendor: Option<String>,
    /// A challenge's kind of check (or an incomplete page's, when its rule names one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<CheckId>,
}

impl Verdict {
    /// No rule held.
    pub fn whole() -> Self {
        Self {
            means: None,
            rule: None,
            vendor: None,
            check: None,
        }
    }

    /// No rule held: the page is whole.
    pub fn is_whole(&self) -> bool {
        self.means.is_none()
    }

    /// The page's content is not all there.
    pub fn is_incomplete(&self) -> bool {
        self.means == Some(Means::Incomplete)
    }

    /// The page is a check put before the page asked for.
    pub fn is_challenge(&self) -> bool {
        self.means == Some(Means::Challenged)
    }

    /// Whom the site turned away, when the page is a refusal: the visitor or the address it came
    /// from.
    pub fn refusal(&self) -> Option<Refusal> {
        match self.means? {
            Means::Challenged | Means::Blocked | Means::Refused => Some(Refusal::Visitor),
            Means::AddressDenied => Some(Refusal::Address),
            Means::RateLimited
            | Means::NotFound
            | Means::SentHome
            | Means::Error
            | Means::Incomplete => None,
        }
    }
}
