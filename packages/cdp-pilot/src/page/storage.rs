//! The page's storage: its localStorage, read through the isolated world, and the cookies the
//! browser sends with an address.

use std::collections::BTreeMap;

use chromey::cdp::browser_protocol::network::GetCookiesParams;

use super::Page;
use crate::error::Result;

/// Reads the cookies the browser holds for an address, from the page's session.
#[derive(Debug, Clone)]
pub struct CookieReader {
    page: chromey::Page,
}

impl CookieReader {
    pub(super) fn of(page: chromey::Page) -> Self {
        Self { page }
    }

    /// The cookies the browser sends with a request to `url` now, each its name and value
    /// (`Network.getCookies`).
    ///
    /// # Errors
    /// The page could not be asked.
    pub async fn cookies_for(&self, url: &str) -> Result<Vec<(String, String)>> {
        let params = GetCookiesParams {
            urls: Some(vec![url.to_string()]),
        };
        let answer = self.page.execute(params).await?;
        Ok(answer
            .result
            .cookies
            .iter()
            .map(|cookie| (cookie.name.clone(), cookie.value.clone()))
            .collect())
    }
}

/// The page origin's localStorage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalStorage {
    /// The origin it is of.
    pub origin: String,
    /// Its entries, by key.
    pub entries: BTreeMap<String, String>,
    /// Why the page would not show it (an opaque origin, storage disabled): it then has no entries.
    pub refused: Option<String>,
}

const READ: &str = "(() => { try { const o = {}; for (let i = 0; i < localStorage.length; i++) { const k = localStorage.key(i); o[k] = localStorage.getItem(k); } return [location.origin, o, null]; } catch (e) { return [location.origin, {}, String(e)]; } })()";

impl Page {
    /// The current document's origin's localStorage.
    ///
    /// # Errors
    /// The page could not be asked.
    pub async fn local_storage(&self) -> Result<LocalStorage> {
        let (origin, entries, refused) = self.in_world(READ).await?;
        Ok(LocalStorage {
            origin,
            entries,
            refused,
        })
    }
}
