//! Cookies and localStorage between session bundles and a page's context.

use std::collections::BTreeMap;

use cdp_pilot::{Context, Page, SetCookie};
use nr_shared::time::Clock;

use crate::interfaces::bundle::{Cookie, SameSite};

fn to_pilot_same_site(s: SameSite) -> cdp_pilot::SameSite {
    match s {
        SameSite::Strict => cdp_pilot::SameSite::Strict,
        SameSite::Lax => cdp_pilot::SameSite::Lax,
        SameSite::None => cdp_pilot::SameSite::None,
    }
}

/// A cookie as the package sets it, the same for every tool.
pub(crate) fn to_param(cookie: &Cookie, origin: &str) -> SetCookie {
    let (url, domain) = if cookie.host_only {
        (Some(cookie.origin_url(origin)), None)
    } else {
        (None, Some(format!(".{}", cookie.domain)))
    };
    SetCookie {
        name: cookie.name.clone(),
        value: cookie.value.clone(),
        url,
        domain,
        path: Some(cookie.path.clone()),
        secure: Some(cookie.secure),
        http_only: Some(cookie.http_only),
        expires: cookie.expires,
        same_site: cookie.same_site.map(to_pilot_same_site),
    }
}

pub(crate) fn from_pilot(cookie: &cdp_pilot::Cookie) -> Cookie {
    Cookie {
        name: cookie.name.clone(),
        value: cookie.value.clone(),
        domain: Cookie::bare_domain(&cookie.domain).to_string(),
        // CDP prefixes domain cookies with a dot.
        host_only: !cookie.domain.starts_with('.'),
        path: cookie.path.clone(),
        expires: (!cookie.session && cookie.expires > 0.0).then_some(cookie.expires),
        secure: cookie.secure,
        http_only: cookie.http_only,
        same_site: cookie.same_site.map(|s| match s {
            cdp_pilot::SameSite::Strict => SameSite::Strict,
            cdp_pilot::SameSite::Lax => SameSite::Lax,
            cdp_pilot::SameSite::None => SameSite::None,
        }),
    }
}

/// The cookie jar a page's cookies are planted in: its browser context's whole jar (`Storage.*`), or
/// the jar its own session reaches (`Network.*`), for a renderer whose contexts take no `Storage`
/// command.
#[derive(Clone, Copy)]
pub(crate) enum Jar<'a> {
    Context(&'a Context),
    Page(&'a Page),
}

/// Why a session's cookies are not all in the jar.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unplanted {
    /// The tool failed `what`.
    #[error("{what}")]
    Tool {
        what: &'static str,
        #[source]
        err: cdp_pilot::Error,
    },
    /// The tool took the cookies but did not keep this one.
    #[error("the tool did not keep the session's cookie `{name}` of {domain}")]
    Dropped { name: String, domain: String },
}

/// Plant `cookies`, a session's of the site whose origin is `origin`, in `jar`: those that have not
/// expired by `clock`, every one of them or none, read back to be sure the tool kept them.
pub(crate) async fn plant(
    jar: Jar<'_>,
    cookies: &[Cookie],
    origin: &str,
    clock: Clock,
) -> Result<(), Unplanted> {
    let now = clock.now_ms() as f64 / 1000.0;
    let live: Vec<&Cookie> = cookies.iter().filter(|c| !c.is_expired(now)).collect();
    if live.is_empty() {
        return Ok(());
    }
    let params: Vec<SetCookie> = live.iter().map(|c| to_param(c, origin)).collect();
    let set = match jar {
        Jar::Context(context) => context.set_cookies(&params).await,
        Jar::Page(page) => page.set_cookies(&params).await,
    };
    set.map_err(|err| Unplanted::Tool {
        what: "set cookies",
        err,
    })?;
    let held = match jar {
        Jar::Context(context) => context.cookies().await,
        Jar::Page(page) => {
            let mut urls: Vec<String> = live.iter().map(|c| c.origin_url(origin)).collect();
            urls.sort_unstable();
            urls.dedup();
            page.cookies(&urls).await
        }
    }
    .map_err(|err| Unplanted::Tool {
        what: "read cookies back",
        err,
    })?;
    let held: Vec<Cookie> = held.iter().map(from_pilot).collect();
    match missing(&live, &held) {
        Some(cookie) => Err(Unplanted::Dropped {
            name: cookie.name.clone(),
            domain: cookie.domain.clone(),
        }),
        None => Ok(()),
    }
}

/// The first of `wanted` that `held` has not, by name, domain, path and value.
fn missing<'a>(wanted: &[&'a Cookie], held: &[Cookie]) -> Option<&'a Cookie> {
    wanted.iter().copied().find(|w| {
        !held.iter().any(|h| {
            h.name == w.name
                && h.value == w.value
                && h.domain.eq_ignore_ascii_case(&w.domain)
                && h.host_only == w.host_only
                && h.path == w.path
        })
    })
}

pub(crate) async fn get_cookies(context: &Context) -> cdp_pilot::Result<Vec<Cookie>> {
    Ok(context.cookies().await?.iter().map(from_pilot).collect())
}

/// What was read of the page origin's localStorage.
pub(crate) struct LocalStorage {
    pub origin: String,
    /// Every entry, whole.
    pub entries: BTreeMap<String, String>,
}

/// The page origin's localStorage, every entry whole.
pub(crate) async fn read_local_storage(page: &Page) -> cdp_pilot::Result<LocalStorage> {
    let read = page.local_storage().await?;
    if let Some(why) = &read.refused {
        tracing::debug!(origin = %read.origin, %why, "the page refused its localStorage: none is kept");
    }
    Ok(LocalStorage {
        origin: read.origin,
        entries: read.entries,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/cdp/storage.rs"]
mod tests;
