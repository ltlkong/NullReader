//! Who a light step presents itself as, and the headers that implies.

mod headers;
mod session;

use std::sync::{Arc, LazyLock};

use nr_shared::model::{Failure, FailureReason};

use self::session::StepSession;
use crate::interfaces::bundle::{AskedHints, BrowserIdentity};
use crate::interfaces::tool::{Connections, HttpClient, HttpSession, ToolError};
use crate::interfaces::{FetchContext, ScrapeError};

/// How a step's record names the identity light presents without a session of a browser's
/// (`StepRecord::identity`).
const BUILT_IN: &str = "builtin/chrome-158-linux";

static IDENTITY: LazyLock<Arc<BrowserIdentity>> = LazyLock::new(|| {
    Arc::new(
        serde_json::from_str(include_str!("chrome-158-linux.json")).expect("chrome-158-linux.json"),
    )
});

/// The identity light presents without a session of a browser's, read once.
pub(crate) fn built_in() -> Arc<BrowserIdentity> {
    IDENTITY.clone()
}

/// The step's HTTP session, presenting the identity the rule chose.
pub(super) struct Opened {
    pub session: Arc<dyn HttpSession>,
    pub identity: Arc<BrowserIdentity>,
}

/// Open the step's session on its `connections`, noting who it presents (`EngineNotes`) and, when
/// the step carries a session, that it holds it.
pub(super) fn open(
    ctx: &FetchContext,
    http: &dyn HttpClient,
    connections: &dyn Connections,
) -> Result<Opened, ScrapeError> {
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
        None => (built_in(), BUILT_IN.to_string(), AskedHints::default()),
    };
    ctx.notes.presented(label);
    let session = connections.session(ctx, &identity)?;
    if ctx.session.is_some() {
        ctx.notes.applied_session();
    }
    let session = Arc::new(StepSession::new(
        session,
        identity.clone(),
        Arc::new(asked),
        ctx.traffic.clone(),
        // A way opened through a proxy is the exit's to open; a direct connection is the site's.
        ctx.proxy_url().map(|_| ctx.notes.clone()),
    ));
    Ok(Opened { session, identity })
}

/// Whether `http` can present the built-in identity: a light engine is not assembled without.
pub(super) fn check(http: &dyn HttpClient) -> Result<(), ToolError> {
    let identity = built_in();
    if !http.presents(&identity) {
        return Err(ToolError::new(format!(
            "the HTTP client cannot reproduce the built-in identity ({})",
            identity.describe()
        )));
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../../../tests/unit/engine/light/identity/mod.rs"]
mod tests;
