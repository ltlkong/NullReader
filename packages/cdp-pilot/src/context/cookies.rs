//! Cookies as plain data: what a context holds, and what is put into one.

use chromey::cdp::browser_protocol::network::{self, CookieParam, CookieSameSite, TimeSinceEpoch};

/// A cookie's [`SameSite`] attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SameSite {
    /// Sent only with its own site's requests.
    Strict,
    /// Sent with its own site's requests and on a navigation to it.
    Lax,
    /// Sent with every request, another site's too.
    None,
}

impl SameSite {
    fn cdp(self) -> CookieSameSite {
        match self {
            SameSite::Strict => CookieSameSite::Strict,
            SameSite::Lax => CookieSameSite::Lax,
            SameSite::None => CookieSameSite::None,
        }
    }

    fn from_cdp(same_site: &CookieSameSite) -> Self {
        match same_site {
            CookieSameSite::Strict => SameSite::Strict,
            CookieSameSite::Lax => SameSite::Lax,
            CookieSameSite::None => SameSite::None,
        }
    }
}

/// A cookie as the browser holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Cookie {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
    /// As the browser writes it: a domain cookie's with a leading dot, a host-only cookie's
    /// without.
    pub domain: String,
    /// The path it is scoped to.
    pub path: String,
    /// Seconds since the epoch; meaningless for a session cookie.
    pub expires: f64,
    /// Gone with the session (no expiry).
    pub session: bool,
    /// Sent over HTTPS only.
    pub secure: bool,
    /// Kept from the page's scripts.
    pub http_only: bool,
    /// Its [`SameSite`] attribute, when it has one.
    pub same_site: Option<SameSite>,
}

impl Cookie {
    pub(crate) fn from_cdp(cookie: &network::Cookie) -> Self {
        Cookie {
            name: cookie.name.clone(),
            value: cookie.value.clone(),
            domain: cookie.domain.clone(),
            path: cookie.path.clone(),
            expires: cookie.expires,
            session: cookie.session,
            secure: cookie.secure,
            http_only: cookie.http_only,
            same_site: cookie.same_site.as_ref().map(SameSite::from_cdp),
        }
    }
}

/// A cookie to put into the browser; each `None` is left to it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SetCookie {
    /// Its name.
    pub name: String,
    /// Its value.
    pub value: String,
    /// The address it is set for: a host-only cookie.
    pub url: Option<String>,
    /// The domain it is set for: a domain cookie.
    pub domain: Option<String>,
    /// The path it is scoped to.
    pub path: Option<String>,
    /// Sent over HTTPS only.
    pub secure: Option<bool>,
    /// Kept from the page's scripts.
    pub http_only: Option<bool>,
    /// Seconds since the epoch; none: a session cookie.
    pub expires: Option<f64>,
    /// Its [`SameSite`] attribute.
    pub same_site: Option<SameSite>,
}

impl SetCookie {
    pub(crate) fn cdp(&self) -> CookieParam {
        let mut param = CookieParam::new(self.name.clone(), self.value.clone());
        param.url.clone_from(&self.url);
        param.domain.clone_from(&self.domain);
        param.path.clone_from(&self.path);
        param.secure = self.secure;
        param.http_only = self.http_only;
        param.expires = self.expires.map(TimeSinceEpoch::new);
        param.same_site = self.same_site.map(SameSite::cdp);
        param
    }
}

#[cfg(test)]
#[path = "../../tests/unit/context/cookies.rs"]
mod tests;
