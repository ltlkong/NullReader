//! What can go wrong, typed by what the caller can do about it.

use std::fmt;
use std::sync::Arc;

use chromey::cdp::js_protocol::runtime::ExceptionDetails;
use chromey::error::CdpError;

/// A result of the package: its [`Error`] unless said otherwise.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// CDP's answer to a method the browser does not implement.
const METHOD_NOT_FOUND: i64 = -32601;

/// How a browser refuses a script sent to a world whose document is gone.
pub(crate) const STALE_CONTEXT: &str = "Cannot find context with specified id";

/// How a browser ends a script whose document went away while it ran.
const CONTEXT_DESTROYED: &str = "Execution context was destroyed";

/// How Chrome ends a command it had passed on to the page's document when the document's host is
/// replaced.
const HOST_REPLACED: &str = "Inspected target navigated or closed";

/// How a browser refuses a command naming what is no more.
const GONE: [&str; 3] = [
    "No node with given id found",
    "Could not find node with given id",
    "No target with given id found",
];

/// How a browser refuses to measure a node it draws no box for.
const NO_BOX: [&str; 2] = [
    "Could not compute content quads",
    "Could not compute box model",
];

/// What went wrong, typed by what the caller can do about it.
#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    /// The connection to the browser is gone: its socket closed or broke, or the browser stopped
    /// answering.
    #[error("{0}")]
    Transport(String),
    /// A command got no answer within the connection's command timeout.
    #[error("request timed out")]
    Timeout,
    /// The browser does not implement this command (CDP's "method not found").
    #[error("not supported by this browser: {0}")]
    Unsupported(String),
    /// The page's main frame went to another document under the command. Not a failure of the page:
    /// the document it shows now is another one ([`crate::Page::documents`]).
    #[error("the page went to another document: {0}")]
    Moved(String),
    /// What the command named is no more.
    #[error("gone: {0}")]
    Gone(String),
    /// The browser refused the command, with CDP's code and message.
    #[error("error {code}: {message}")]
    Refused {
        /// CDP's error code.
        code: i64,
        /// CDP's message.
        message: String,
    },
    /// What failed, in the browser's own words.
    #[error("{0}")]
    Message(String),
    /// A script threw (a selector that is not one throws too).
    #[error("{0}")]
    Script(String),
    /// What was asked of an element does not fit the page.
    #[error("{0}")]
    Element(String),
    /// The page's events ended: the page is gone.
    #[error("the page went away")]
    PageGone,
    /// The browser did not start ([`crate::Process::start`]).
    #[error("{what}")]
    Launch {
        /// How far the start got.
        what: String,
        /// Why, as the system said.
        #[source]
        source: Option<Arc<std::io::Error>>,
    },
    /// The browser was not reached for a reason of the connector's own ([`crate::Connector`]).
    #[error(transparent)]
    Connector(Arc<dyn std::error::Error + Send + Sync>),
    /// Anything else (an answer that does not decode, a task that died).
    #[error("{0}")]
    Other(String),
}

impl Error {
    /// The connection itself is gone (as opposed to one command failing).
    pub fn is_transport(&self) -> bool {
        matches!(self, Error::Transport(_))
    }

    /// The browser did not start, at `what`.
    pub(crate) fn launch(what: impl Into<String>, source: Option<std::io::Error>) -> Self {
        Error::Launch {
            what: what.into(),
            source: source.map(Arc::new),
        }
    }

    /// The connector's own reason the browser was not reached.
    pub fn connector(err: impl std::error::Error + Send + Sync + 'static) -> Self {
        Error::Connector(Arc::new(err))
    }
}

/// Two errors are equal when they are of one kind and say the same, their causes included.
impl PartialEq for Error {
    fn eq(&self, other: &Self) -> bool {
        if std::mem::discriminant(self) != std::mem::discriminant(other) {
            return false;
        }
        let (mut mine, mut theirs): (
            Option<&dyn std::error::Error>,
            Option<&dyn std::error::Error>,
        ) = (Some(self), Some(other));
        loop {
            match (mine, theirs) {
                (None, None) => return true,
                (Some(a), Some(b)) if a.to_string() == b.to_string() => {
                    (mine, theirs) = (a.source(), b.source());
                }
                _ => return false,
            }
        }
    }
}

/// A script's exception as one line: the thrown value's description, or the browser's text for it.
fn exception(details: &ExceptionDetails) -> String {
    details
        .exception
        .as_ref()
        .and_then(|e| e.description.clone())
        .unwrap_or_else(|| details.text.clone())
}

impl From<CdpError> for Error {
    fn from(err: CdpError) -> Self {
        match err {
            CdpError::Ws(e) => Error::Transport(e.to_string()),
            CdpError::Io(e) => Error::Transport(e.to_string()),
            CdpError::ChannelSendError(e) => Error::Transport(e.to_string()),
            err @ CdpError::NoResponse => Error::Transport(err.to_string()),
            CdpError::Timeout => Error::Timeout,
            CdpError::Chrome(refusal) => Error::refused(refusal),
            CdpError::ChromeMessage(text) => Error::Message(text),
            CdpError::JavascriptException(details) => Error::Script(exception(&details)),
            other => Error::Other(other.to_string()),
        }
    }
}

impl Error {
    /// What the browser's refusal of a command is: CDP tells each with its code and its message
    /// alone.
    pub(crate) fn refused(refusal: chromey::types::Error) -> Error {
        let chromey::types::Error { code, message } = refusal;
        if code == METHOD_NOT_FOUND {
            Error::Unsupported(message)
        } else if [STALE_CONTEXT, CONTEXT_DESTROYED, HOST_REPLACED]
            .iter()
            .any(|moved| message.contains(moved))
        {
            Error::Moved(message)
        } else if GONE.iter().any(|gone| message.contains(gone)) {
            Error::Gone(message)
        } else if NO_BOX.iter().any(|none| message.contains(none)) {
            Error::Element(message)
        } else {
            Error::Refused { code, message }
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(err: serde_json::Error) -> Self {
        Error::Other(err.to_string())
    }
}

/// `err` written with its sources, each after a colon: `what: why: cause`, as a log line shows it.
pub(crate) fn chain<'a>(err: &'a (dyn std::error::Error + 'static)) -> Chain<'a> {
    Chain(err)
}

/// An error written with its sources ([`chain`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Chain<'a>(&'a (dyn std::error::Error + 'static));

impl fmt::Display for Chain<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)?;
        let mut source = self.0.source();
        while let Some(cause) = source {
            write!(f, ": {cause}")?;
            source = cause.source();
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/error/mod.rs"]
mod tests;
