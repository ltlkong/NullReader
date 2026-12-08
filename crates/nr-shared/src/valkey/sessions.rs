//! [`SessionStore`] on Valkey (the keys: [`keys::sessions`], [`keys::sessions_of_seed`],
//! [`keys::session_lifetimes`]).

use std::sync::LazyLock;

use async_trait::async_trait;
use redis::{Script, ScriptInvocation};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::conn::Kv;
use super::keys;
use super::lua;
use super::signals::{self, fields};
use crate::model::Country;
use crate::sessions::{Change, KnownLifetime, PooledSession, SessionStore, SiteSessions};
use crate::stores::{BusError, Hear};

/// What follows a session's storage key in the name of its proven mark's field.
pub(crate) const PROVEN: &str = "\tproven";

pub(crate) static ADD_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/session_add.lua")]));
pub(crate) static PROVE_SCRIPT: LazyLock<Script> =
    LazyLock::new(|| lua::script(&[include_str!("scripts/session_prove.lua")]));
static EXIT_GONE_SCRIPT: LazyLock<Script> = LazyLock::new(|| {
    lua::script(&[
        lua::SESSION_COMMON,
        include_str!("scripts/session_exit_gone.lua"),
    ])
});
static DISCARD_SCRIPT: LazyLock<Script> = LazyLock::new(|| {
    lua::script(&[
        lua::SESSION_COMMON,
        include_str!("scripts/session_discard.lua"),
    ])
});

/// [`SessionStore::add`] as one call of [`ADD_SCRIPT`].
pub(crate) fn add_call(
    origin: &str,
    session: &PooledSession,
    replaces: Option<&str>,
) -> Result<ScriptInvocation<'static>, BusError> {
    let keys = [
        keys::sessions_of_seed(&session.exit.id),
        keys::sessions(origin),
    ];
    let cfg = json!({
        "storage_key": session.storage_key(),
        "session": serde_json::to_string(session)?,
        "until": session.ends_at_ms().to_string(),
        "replaces": replaces.unwrap_or(""),
        "origin": origin,
    });
    Ok(lua::call(&ADD_SCRIPT, &keys, &cfg))
}

/// [`SessionStore::prove`] as one call of [`PROVE_SCRIPT`].
pub(crate) fn prove_call(origin: &str, storage_key: &str) -> ScriptInvocation<'static> {
    let cfg = json!({"storage_key": storage_key, "origin": origin});
    lua::call(&PROVE_SCRIPT, &[keys::sessions(origin)], &cfg)
}

/// The pool's sessions and the origins' measured lifetimes in Valkey.
#[derive(Debug, Clone)]
pub struct ValkeySessionStore {
    kv: Kv,
}

impl ValkeySessionStore {
    /// The sessions and lifetimes on the connection `kv`.
    pub fn new(kv: Kv) -> Self {
        Self { kv }
    }
}

#[async_trait]
impl SessionStore for ValkeySessionStore {
    async fn read(&self, origin: &str) -> Result<SiteSessions, BusError> {
        let (stored, lifetimes): (Vec<(String, String)>, Vec<(String, String)>) = redis::pipe()
            .hgetall(keys::sessions(origin))
            .hgetall(keys::session_lifetimes(origin))
            .query_async(&mut self.kv.conn())
            .await?;
        // An entry that does not read fails the read, with its key.
        let (marks, sessions): (Vec<_>, Vec<_>) = stored
            .iter()
            .partition(|(field, _)| field.ends_with(PROVEN));
        let sessions = sessions
            .into_iter()
            .map(|(field, raw)| {
                let mut session =
                    serde_json::from_str::<PooledSession>(raw).map_err(|err| BusError::Decode {
                        key: format!("{} {field}", keys::sessions(origin)),
                        what: "not a pooled session".into(),
                        source: Some(err.into()),
                    })?;
                let mark = format!("{field}{PROVEN}");
                session.session.proven |= marks.iter().any(|(m, _)| *m == mark);
                Ok(std::sync::Arc::new(session))
            })
            .collect::<Result<_, BusError>>()?;
        let lifetimes = lifetimes
            .into_iter()
            .map(|(country, raw)| {
                let unread = |what: String| BusError::Decode {
                    key: format!("{} {country}", keys::session_lifetimes(origin)),
                    what,
                    source: None,
                };
                let lifetime = KnownLifetime::read(&fields(&raw)).map_err(unread)?;
                let country = Country::parse(&country).map_err(|err| unread(err.to_string()))?;
                Ok((country, lifetime))
            })
            .collect::<Result<_, BusError>>()?;
        Ok(SiteSessions {
            sessions,
            lifetimes,
        })
    }

    async fn add(
        &self,
        origin: &str,
        session: &PooledSession,
        replaces: Option<&str>,
    ) -> Result<(), BusError> {
        let _: i64 = add_call(origin, session, replaces)?
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn discard(&self, origin: &str, storage_key: &str) -> Result<(), BusError> {
        let cfg = json!({"storage_key": storage_key});
        let _: i64 = lua::call(&DISCARD_SCRIPT, &[keys::sessions(origin)], &cfg)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn prove(&self, origin: &str, storage_key: &str) -> Result<(), BusError> {
        let _: i64 = prove_call(origin, storage_key)
            .invoke_async(&mut self.kv.conn())
            .await?;
        Ok(())
    }

    async fn exit_gone(&self, seed_id: &str) -> Result<usize, BusError> {
        let gone: usize = lua::call(
            &EXIT_GONE_SCRIPT,
            &[keys::sessions_of_seed(seed_id)],
            &json!({}),
        )
        .invoke_async(&mut self.kv.conn())
        .await?;
        Ok(gone)
    }

    async fn set_lifetime(
        &self,
        origin: &str,
        country: Country,
        lifetime: Option<KnownLifetime>,
    ) -> Result<(), BusError> {
        let key = keys::session_lifetimes(origin);
        let country = country.as_str();
        let mut pipe = redis::pipe();
        pipe.atomic();
        match lifetime {
            Some(l) => {
                let value = l.stored();
                // The field expires when the lifetime is no longer known.
                pipe.hset(&key, country, &value)
                    .ignore()
                    .cmd("HPEXPIREAT")
                    .arg(&key)
                    .arg(l.forgotten_at_ms)
                    .arg("FIELDS")
                    .arg(1)
                    .arg(country)
                    .ignore()
                    .publish(
                        keys::CH_HELD_SESSIONS,
                        format!("life\t{origin}\t{country}\t{value}"),
                    )
                    .ignore();
            }
            None => {
                pipe.hdel(&key, country)
                    .ignore()
                    .publish(keys::CH_HELD_SESSIONS, format!("life\t{origin}\t{country}"))
                    .ignore();
            }
        }
        let _: () = pipe.query_async(&mut self.kv.conn()).await?;
        Ok(())
    }

    fn follow(&self, shutdown: CancellationToken, hear: Hear<Change>) {
        signals::hear(
            &self.kv,
            keys::CH_HELD_SESSIONS,
            shutdown,
            |message| change(message).map(|change| vec![change]),
            hear,
        );
    }
}

/// A change as published ([`keys::CH_HELD_SESSIONS`]); one that does not read is the error, saying
/// why.
fn change(message: &str) -> Result<Change, String> {
    let fields = fields(message);
    let [what, origin, rest @ ..] = &fields[..] else {
        return Err("no change and origin".into());
    };
    let origin = origin.to_string();
    Ok(match (*what, rest) {
        ("add", [json]) => Change::Added {
            origin,
            session: Box::new(serde_json::from_str(json).map_err(|err| err.to_string())?),
        },
        ("del", [storage_key]) => Change::Removed {
            origin,
            storage_key: storage_key.to_string(),
        },
        ("proven", [storage_key]) => Change::Proven {
            origin,
            storage_key: storage_key.to_string(),
        },
        ("life", [country]) => Change::Lifetime {
            origin,
            country: Country::parse(country).map_err(|err| err.to_string())?,
            lifetime: None,
        },
        ("life", [country, fields @ ..]) => Change::Lifetime {
            origin,
            country: Country::parse(country).map_err(|err| err.to_string())?,
            lifetime: Some(KnownLifetime::read(fields)?),
        },
        _ => return Err("no such change".into()),
    })
}

#[cfg(test)]
#[path = "../../tests/unit/valkey/sessions.rs"]
mod tests;
