//! Who a light step presents itself as, and the headers that implies.

mod builtin;
mod headers;
mod session;

use std::sync::Arc;

use nr_shared::model::{Failure, FailureReason};

pub use self::builtin::built_in;
use self::session::IdentitySession;
use super::SetupError;
use super::traffic::CountedSession;
use crate::engine::hints::AskedHints;
use crate::interfaces::bundle::BrowserIdentity;
use crate::interfaces::tool::{HttpClient, HttpSession};
use crate::interfaces::{FetchContext, ScrapeError};

/// The step's HTTP session, presenting the identity the rule chose, and its own id (a UUID v7).
pub(super) struct Opened {
    pub session: Arc<dyn HttpSession>,
    pub identity: Arc<BrowserIdentity>,
    pub context: String,
}

/// Open the step's session, noting who it presents (`EngineNotes`) and, when the step carries a
/// session, that it holds it.
pub(super) fn open(ctx: &FetchContext, http: &dyn HttpClient) -> Result<Opened, ScrapeError> {
    let (identity, label, asked) = match &ctx.session {
        Some(session) => {
            let manifest = &session.manifest;
            let identity = Arc::new(manifest.identity.clone());
            if !http.presents(&identity) {
                return Err(Failure::new(
                    FailureReason::RenderFailed,
                    format!(
                        "the session was captured by {}, which this HTTP client cannot reproduce",
                        identity.describe()
                    ),
                )
                .into());
            }
            let label = format!("session/{}", identity.describe());
            (identity, label, AskedHints::from(&manifest.asked_hints))
        }
        None => (built_in(), builtin::NAME.to_string(), AskedHints::default()),
    };
    ctx.notes.presented(label);
    let session = http.session(ctx, &identity)?;
    if ctx.session.is_some() {
        ctx.notes.applied_session();
    }
    let session = Arc::new(CountedSession::new(session, ctx.traffic.clone()));
    let session = Arc::new(IdentitySession::new(
        session,
        identity.clone(),
        Arc::new(asked),
    ));
    Ok(Opened {
        session,
        identity,
        context: uuid::Uuid::now_v7().to_string(),
    })
}

/// Whether `http` can present the built-in identity: a light engine is not assembled without.
pub(super) fn check(http: &dyn HttpClient) -> Result<(), SetupError> {
    let identity = built_in();
    if !http.presents(&identity) {
        return Err(SetupError::new(format!(
            "the HTTP client cannot reproduce the built-in identity ({})",
            identity.describe()
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../tests/unit/engine/light/identity/mod.rs"]
mod tests;
