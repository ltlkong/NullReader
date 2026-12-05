//! What the pool keeps.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::model::{EngineClass, ExitBinding, ScraperKind, SessionRef};

/// A session in the pool: the bundle's reference and the exit it was captured through.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PooledSession {
    /// The bundle's reference: where it is, who captured it, when, and until when it is kept.
    #[serde(flatten)]
    pub session: SessionRef,
    /// The exit it was captured through.
    pub exit: ExitBinding,
}

impl PooledSession {
    /// The session `session`, captured through `exit`.
    pub fn new(session: SessionRef, exit: ExitBinding) -> Self {
        Self { session, exit }
    }

    /// Where its bundle is in storage: the key that names it in the pool.
    pub fn storage_key(&self) -> &str {
        &self.session.storage_key
    }

    /// When it ends (unix ms): its bundle expires, or its exit stops existing, whichever is first.
    pub fn ends_at_ms(&self) -> u64 {
        self.exit
            .expires_at_ms()
            .map_or(self.session.expires_at_ms, |at| {
                at.min(self.session.expires_at_ms)
            })
    }

    /// The country its exit comes out in, as the seed's check placed it when the session was
    /// captured ([`crate::model::ProxyRef::country`]).
    pub fn country(&self) -> Option<&str> {
        self.exit.proxy.country()
    }

    /// Whether a step of `kind` (of `class`) may carry it.
    pub fn carried_by(&self, kind: &ScraperKind, class: EngineClass) -> bool {
        match class {
            EngineClass::Light => true,
            EngineClass::Heavy => *kind == self.session.scraper,
        }
    }
}

/// How long a site's sessions live for the tasks of one country.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownLifetime {
    /// A session this old or older is not lent.
    pub ms: u64,
    /// The measurement is forgotten then (unix ms).
    pub forgotten_at_ms: u64,
}

impl KnownLifetime {
    /// As stored and published: `<ms>\t<forgotten at ms>`.
    pub(crate) fn stored(&self) -> String {
        format!("{}\t{}", self.ms, self.forgotten_at_ms)
    }

    /// As [`Self::stored`] wrote it; anything else is the error, saying what was read.
    pub(crate) fn read(fields: &[&str]) -> Result<Self, String> {
        let unread = || format!("a lifetime {:?} does not read", fields.join("\t"));
        match fields {
            [ms, forgotten_at_ms] => Ok(Self {
                ms: ms.parse().map_err(|_| unread())?,
                forgotten_at_ms: forgotten_at_ms.parse().map_err(|_| unread())?,
            }),
            _ => Err(unread()),
        }
    }
}

/// What the pool holds under one origin.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SiteSessions {
    /// The site's sessions.
    pub sessions: Vec<Arc<PooledSession>>,
    /// How long the site's sessions live for the tasks of each country (ISO code, upper case).
    pub lifetimes: BTreeMap<String, KnownLifetime>,
}

impl SiteSessions {
    /// How long the site's sessions live for a task of `country` (any case).
    pub fn lifetime_ms(&self, country: &str, now_ms: u64) -> Option<u64> {
        self.lifetimes
            .get(&country.to_ascii_uppercase())
            .filter(|l| l.forgotten_at_ms > now_ms)
            .map(|l| l.ms)
    }

    /// The lifetime for `country` set, or with `None` no longer known.
    pub fn set_lifetime(&mut self, country: &str, lifetime: Option<KnownLifetime>) {
        let country = country.to_ascii_uppercase();
        match lifetime {
            Some(lifetime) => {
                self.lifetimes.insert(country, lifetime);
            }
            None => {
                self.lifetimes.remove(&country);
            }
        }
    }

    /// `session` added: it takes the place of the one with its storage key.
    pub fn put(&mut self, session: PooledSession, now_ms: u64) {
        self.remove(session.storage_key());
        self.sessions.retain(|s| s.ends_at_ms() > now_ms);
        self.sessions.push(Arc::new(session));
    }

    /// Note that the session with `storage_key` got a user a whole page, if it is held.
    pub fn prove(&mut self, storage_key: &str) {
        for session in &mut self.sessions {
            if session.storage_key() == storage_key {
                Arc::make_mut(session).session.proven = true;
            }
        }
    }

    /// Drop the session with `storage_key`; true if it was held.
    pub fn remove(&mut self, storage_key: &str) -> bool {
        let before = self.sessions.len();
        self.sessions.retain(|s| s.storage_key() != storage_key);
        self.sessions.len() != before
    }
}
