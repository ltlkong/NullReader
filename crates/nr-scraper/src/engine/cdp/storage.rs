//! Cookies and localStorage between session bundles and a page's context.

use std::collections::BTreeMap;

use cdp_pilot::{Context, Page, SetCookie};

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

/// Put `cookies`, a session's of the site whose origin is `origin`, into the context, those that
/// have not expired at `now_secs`, and read them back.
pub(crate) async fn set_cookies(
    context: &Context,
    cookies: &[Cookie],
    origin: &str,
    now_secs: f64,
) -> Result<(), String> {
    let live: Vec<&Cookie> = cookies.iter().filter(|c| !c.is_expired(now_secs)).collect();
    if live.is_empty() {
        return Ok(());
    }
    let params: Vec<SetCookie> = live.iter().map(|c| to_param(c, origin)).collect();
    context
        .set_cookies(&params)
        .await
        .map_err(|e| format!("the browser refused the session's cookies: {e}"))?;
    let held = get_cookies(context)
        .await
        .map_err(|e| format!("the session's cookies could not be read back: {e}"))?;
    match missing(&live, &held) {
        Some(cookie) => Err(format!(
            "the browser did not keep the session's cookie `{}` of {}",
            cookie.name, cookie.domain
        )),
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
