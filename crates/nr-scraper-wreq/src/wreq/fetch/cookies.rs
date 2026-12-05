//! A session's cookie jar: session-bundle cookies in, every cookie out.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use http::{HeaderValue, Uri, Version};
use nr_scraper::interfaces::bundle::{Cookie, SameSite};
use wreq::cookie::{CookieStore, Cookies, Jar};

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

/// `Set-Cookie` line that recreates `cookie` in a jar.
pub(crate) fn set_cookie_line(cookie: &Cookie, now: f64) -> String {
    let mut line = format!(
        "{}={}; Path={}",
        cookie.name,
        cookie.value,
        if cookie.path.is_empty() {
            "/"
        } else {
            &cookie.path
        }
    );
    if !cookie.host_only {
        line.push_str(&format!("; Domain={}", cookie.domain));
    }
    if let Some(expires) = cookie.expires {
        line.push_str(&format!("; Max-Age={}", (expires - now).max(1.0) as u64));
    }
    if cookie.secure {
        line.push_str("; Secure");
    }
    if cookie.http_only {
        line.push_str("; HttpOnly");
    }
    match cookie.same_site {
        Some(SameSite::Strict) => line.push_str("; SameSite=Strict"),
        Some(SameSite::Lax) => line.push_str("; SameSite=Lax"),
        Some(SameSite::None) => line.push_str("; SameSite=None"),
        None => {}
    }
    line
}

#[derive(Default)]
pub(crate) struct SessionJar {
    jar: Jar,
    /// Hosts that set or were given a cookie.
    hosts: Mutex<BTreeSet<String>>,
}

impl SessionJar {
    /// A jar holding the session's cookies that have not expired, each set from the origin it was
    /// set on ([`Cookie::origin_url`]: `origin` is the origin of the session's site).
    pub(crate) fn holding(cookies: &[Cookie], origin: &str) -> Result<Self, String> {
        let jar = Self::default();
        let now = now_secs();
        for cookie in cookies.iter().filter(|c| !c.is_expired(now)) {
            jar.remember(&cookie.domain);
            let url = cookie.origin_url(origin);
            jar.jar.add(set_cookie_line(cookie, now), url.as_str());
            let held = jar
                .jar
                .get(&cookie.name, url.as_str())
                .is_some_and(|c| c.value() == cookie.value);
            if !held {
                return Err(format!(
                    "the cookie jar refused the session's cookie `{}` of {}",
                    cookie.name, cookie.domain
                ));
            }
        }
        Ok(jar)
    }

    fn remember(&self, host: &str) {
        self.hosts
            .lock()
            .expect("hosts lock")
            .insert(host.to_ascii_lowercase());
    }

    /// The host whose scope holds this host-only cookie.
    fn host_of(&self, name: &str, path: &str, value: &str) -> Option<String> {
        let hosts = self.hosts.lock().expect("hosts lock");
        hosts
            .iter()
            .find(|host| {
                self.jar
                    .get(name, format!("http://{host}{path}"))
                    .is_some_and(|c| c.value() == value)
            })
            .cloned()
    }

    /// Everything the jar holds.
    pub(crate) fn snapshot(&self) -> Result<Vec<Cookie>, String> {
        let now = now_secs();
        self.jar
            .get_all()
            .map(|c| {
                let path = c
                    .path()
                    .ok_or_else(|| format!("the jar holds the cookie `{}` with no path", c.name()))?
                    .to_string();
                let (domain, host_only) = if let Some(d) = c.domain() {
                    (Cookie::bare_domain(d).to_string(), false)
                } else {
                    let host = self.host_of(c.name(), &path, c.value()).ok_or_else(|| {
                        format!(
                            "no host is known to hold the host-only cookie `{}`",
                            c.name()
                        )
                    })?;
                    (host, true)
                };
                let expires = match (c.max_age(), c.expires()) {
                    (Some(age), _) => Some(now + age.as_secs_f64()),
                    (None, Some(at)) => at.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs_f64()),
                    (None, None) => None,
                };
                let same_site = if c.same_site_strict() {
                    Some(SameSite::Strict)
                } else if c.same_site_lax() {
                    Some(SameSite::Lax)
                } else {
                    None
                };
                Ok(Cookie {
                    name: c.name().to_string(),
                    value: c.value().to_string(),
                    domain,
                    host_only,
                    path,
                    expires,
                    secure: c.secure(),
                    http_only: c.http_only(),
                    same_site,
                })
            })
            .collect()
    }
}

impl CookieStore for SessionJar {
    fn set_cookies(&self, cookie_headers: &mut dyn Iterator<Item = &HeaderValue>, uri: &Uri) {
        if let Some(host) = uri.host() {
            self.remember(host);
        }
        self.jar.set_cookies(cookie_headers, uri);
    }

    fn cookies(&self, uri: &Uri, version: Version) -> Cookies {
        self.jar.cookies(uri, version)
    }
}

/// The session's jar for one request that carries cookies of its requester too.
pub(crate) struct WithRequesterCookies {
    pub jar: Arc<SessionJar>,
    pub host: String,
    /// Each cookie's name, and its `name=value` pair as sent.
    pub cookies: Vec<(String, HeaderValue)>,
}

/// The requester's `cookies` as they are sent; one that makes no header value is the error, naming
/// it.
pub(crate) fn requester_pairs(
    cookies: Vec<(String, String)>,
) -> Result<Vec<(String, HeaderValue)>, String> {
    cookies
        .into_iter()
        .map(
            |(name, value)| match HeaderValue::from_str(&format!("{name}={value}")) {
                Ok(pair) => Ok((name, pair)),
                Err(_) => Err(format!(
                    "the requester's cookie `{name}` makes no header value"
                )),
            },
        )
        .collect()
}

impl CookieStore for WithRequesterCookies {
    fn set_cookies(&self, cookie_headers: &mut dyn Iterator<Item = &HeaderValue>, uri: &Uri) {
        self.jar.set_cookies(cookie_headers, uri);
    }

    fn cookies(&self, uri: &Uri, version: Version) -> Cookies {
        let own = self.jar.cookies(uri, version);
        if !uri
            .host()
            .is_some_and(|h| h.eq_ignore_ascii_case(&self.host))
        {
            return own;
        }
        let sent: BTreeSet<String> = self
            .jar
            .jar
            .matches(uri.to_string().as_str())
            .map(|c| c.name().to_string())
            .collect();
        let extra: Vec<HeaderValue> = self
            .cookies
            .iter()
            .filter(|(name, _)| !sent.contains(name))
            .map(|(_, pair)| pair.clone())
            .collect();
        if extra.is_empty() {
            return own;
        }
        let mut pairs: Vec<HeaderValue> = match own {
            Cookies::Compressed(value) => vec![value],
            Cookies::Uncompressed(values) => values,
            _ => Vec::new(),
        };
        pairs.extend(extra);
        if matches!(version, Version::HTTP_2 | Version::HTTP_3) {
            return Cookies::Uncompressed(pairs);
        }
        Cookies::Compressed(joined(&pairs))
    }
}

/// One [`Cookie`] header of `pairs`, as HTTP/1.1 sends them: header values joined by `; ` are one.
fn joined(pairs: &[HeaderValue]) -> HeaderValue {
    let bytes = pairs
        .iter()
        .map(HeaderValue::as_bytes)
        .collect::<Vec<_>>()
        .join(&b"; "[..]);
    HeaderValue::from_bytes(&bytes).expect("header values joined by `; ` are one")
}

#[cfg(test)]
#[path = "../../../tests/unit/wreq/fetch/cookies.rs"]
mod tests;
