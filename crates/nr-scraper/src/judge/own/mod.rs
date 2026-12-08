//! A live page's own requests its site did not serve as asked ([`OwnRequest`]), and the rules
//! that read them (`of: own-request`), in one place:
//!
//! * `kept`: those of a document, kept as the page's requests end ([`Kept`])
//! * `rules`: what a seed set's rules of own requests are and read, checked as the set compiles
//!   ([`Own`], [`check`])
//! * `held`: which of those rules hold of a page's own requests ([`held`])

mod held;
mod kept;
mod rules;

use bytes::Bytes;
use http::HeaderMap;
use http::header::{LOCATION, SET_COOKIE};
use url::Url;

pub(crate) use self::held::held;
pub(crate) use self::kept::Kept;
pub(crate) use self::rules::{Own, check};

/// Own requests kept of one document (each place of the site once).
pub const OWN_REQUESTS: usize = 16;
/// The start of an own request's body that is kept.
pub(super) const BODY_BYTES: usize = 8 << 10;
/// The names and values of an own request's headers and cookie names kept.
pub(super) const HEADER_BYTES: usize = 8 << 10;
/// An address longer than this is kept cut.
pub(super) const ADDRESS_BYTES: usize = 2048;

/// One own request the site did not serve as asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnRequest {
    asked_url: String,
    final_url: String,
    /// `None`: the site reset it rather than reply.
    reply: Option<OwnReply>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OwnReply {
    status: u16,
    headers: HeaderMap,
    cookies: Vec<String>,
    body: Bytes,
}

fn cut(address: &str) -> String {
    let mut end = address.len().min(ADDRESS_BYTES);
    while !address.is_char_boundary(end) {
        end -= 1;
    }
    address[..end].to_string()
}

/// Names of the cookies `headers` set.
pub(crate) fn cookie_names(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    headers
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split_once('='))
        .map(|(name, _)| name.trim())
        .filter(|name| !name.is_empty())
}

impl OwnRequest {
    /// A request to `asked` the site reset.
    pub fn reset(asked: &str) -> Self {
        Self {
            asked_url: cut(asked),
            final_url: cut(asked),
            reply: None,
        }
    }

    /// A request to `asked` replied with `status` and `headers`.
    pub fn replied(asked: &str, from: Option<&str>, status: u16, headers: &HeaderMap) -> Self {
        let sent_to = || {
            let location = headers.get(LOCATION)?.to_str().ok()?;
            let to = Url::parse(asked).ok()?.join(location).ok()?;
            (300..400).contains(&status).then(|| to.to_string())
        };
        let final_url = match from {
            Some(from) => cut(from),
            None => sent_to().map_or_else(|| cut(asked), |to| cut(&to)),
        };
        let mut left = HEADER_BYTES;
        let mut fits = |bytes: usize| {
            let fits = bytes <= left;
            left = if fits { left - bytes } else { 0 };
            fits
        };
        let mut kept = HeaderMap::new();
        for (name, value) in headers {
            if name != SET_COOKIE && fits(name.as_str().len() + value.len()) {
                kept.append(name.clone(), value.clone());
            }
        }
        let cookies = cookie_names(headers)
            .filter(|name| fits(name.len()))
            .map(str::to_string)
            .collect();
        Self {
            asked_url: cut(asked),
            final_url,
            reply: Some(OwnReply {
                status,
                headers: kept,
                cookies,
                body: Bytes::new(),
            }),
        }
    }

    /// With the start of its reply's body (`body`: the body, or any start of it); a reset request
    /// has none.
    #[must_use]
    pub fn with_body(mut self, body: &[u8]) -> Self {
        if let Some(reply) = &mut self.reply {
            reply.body = Bytes::copy_from_slice(&body[..body.len().min(BODY_BYTES)]);
        }
        self
    }

    /// The request's address.
    pub fn asked_url(&self) -> &str {
        &self.asked_url
    }

    /// Where its reply came from or sends it; the address asked otherwise.
    pub fn final_url(&self) -> &str {
        &self.final_url
    }

    /// Its reply's status; `None`: the site reset it.
    pub fn status(&self) -> Option<u16> {
        self.reply.as_ref().map(|r| r.status)
    }

    /// Its reply's headers, cookie names and the start of its body; `None`: the site reset it.
    pub fn reply(&self) -> Option<(&HeaderMap, &[String], &Bytes)> {
        self.reply
            .as_ref()
            .map(|r| (&r.headers, r.cookies.as_slice(), &r.body))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/judge/own/mod.rs"]
mod tests;
