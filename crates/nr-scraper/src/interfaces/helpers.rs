//! Small utilities several engines need: a step's exit ([`Exit`], [`proxy_url`]) and a background
//! task aborted when dropped ([`AbortOnDrop`]).

use nr_shared::model::{Failure, FailureReason, ProxyKind, ProxyRef, SESSION_PLACEHOLDER};
use tokio::task::JoinHandle;
use url::Url;

/// The proxy server a step must connect through, checked against its seed kind.
///
/// # Errors
/// A [`Failure`] ([`FailureReason::Internal`], ours: the planner gave the step a seed it should not
/// have) when the seed does not fit its kind.
pub fn proxy_url(proxy: Option<&ProxyRef>) -> Result<Option<&str>, Failure> {
    let Some(proxy) = proxy else { return Ok(None) };
    let internal = Failure::internal;
    match (proxy.kind, proxy.url.as_deref()) {
        (ProxyKind::Local, None) => Ok(None),
        (ProxyKind::Local, Some(_)) => Err(internal(format!(
            "local seed {} must not carry a url",
            proxy.id
        ))),
        (_, None) => Err(internal(format!(
            "{} seed {} has no url",
            proxy.kind.as_str(),
            proxy.id
        ))),
        (_, Some(url)) if url.contains(SESSION_PLACEHOLDER) => Err(internal(format!(
            "seed {}: session token was not substituted",
            proxy.id
        ))),
        (_, Some(url)) => Ok(Some(url)),
    }
}

/// A step's exit as a client connects to it: its proxy's server and its credentials
/// (percent-decoded).
#[derive(Clone, PartialEq, Eq)]
pub struct Exit {
    /// `http`, `https`, `socks5`, ...
    pub scheme: String,
    /// As its URL writes it: an IPv6 address in brackets.
    pub host: String,
    /// Its port, the scheme's own when its URL writes none.
    pub port: u16,
    /// The user name its URL carries, percent-decoded.
    pub username: Option<String>,
    /// The password its URL carries, percent-decoded.
    pub password: Option<String>,
}

impl std::fmt::Debug for Exit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Exit")
            .field("server", &self.server())
            .field("credentials", &self.has_credentials())
            .finish()
    }
}

impl Exit {
    /// The exit of a step's seed (see [`proxy_url`]): `None` to connect directly.
    ///
    /// # Errors
    /// [`proxy_url`]'s, and a [`Failure`] of the exit's proxy ([`FailureReason::ProxyUnavailable`])
    /// when its URL cannot be read.
    pub fn of_seed(proxy: Option<&ProxyRef>) -> Result<Option<Self>, Failure> {
        let Some(url) = proxy_url(proxy)? else {
            return Ok(None);
        };
        Self::parse(url)
            .map(Some)
            .map_err(|e| Failure::new(FailureReason::ProxyUnavailable, e))
    }

    pub(crate) fn parse(raw: &str) -> Result<Self, String> {
        let url = Url::parse(raw).map_err(|e| format!("invalid proxy url: {e}"))?;
        let host = url.host_str().ok_or("proxy url has no host")?;
        let port = url.port_or_known_default().ok_or("proxy url has no port")?;
        // Percent-decode userinfo; a literal `+` is not a space here.
        let decode = |s: &str| {
            url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
                .next()
                .map_or_default(|(_, v)| v.into_owned())
        };
        let username = (!url.username().is_empty()).then(|| decode(url.username()));
        let password = url.password().map(decode);
        Ok(Self {
            scheme: url.scheme().to_string(),
            host: host.to_string(),
            port,
            username,
            password,
        })
    }

    /// `scheme://host:port`, with no credentials.
    pub fn server(&self) -> String {
        format!("{}://{}:{}", self.scheme, self.host, self.port)
    }

    /// Whether its URL carries credentials.
    pub fn has_credentials(&self) -> bool {
        self.username.is_some()
    }
}

/// Aborts a background task when dropped.
#[derive(Debug)]
pub struct AbortOnDrop<T>(pub JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
#[path = "../../tests/unit/interfaces/helpers.rs"]
mod tests;
