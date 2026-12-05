//! Browser contexts: each its own cookies, storage, cache and proxy, like a separate profile, and
//! the pages opened in one.

mod cookies;

use chromey::cdp::browser_protocol::browser::{BrowserContextId, PermissionType};
use chromey::cdp::browser_protocol::storage::{GetCookiesParams, SetCookiesParams};
use chromey::cdp::browser_protocol::target::{CreateBrowserContextParams, CreateTargetParams};
use chromey::types::MethodId;
use chromey::{Command, Method};
use serde::{Deserialize, Serialize};

pub use self::cookies::{Cookie, SameSite, SetCookie};
use crate::browser::Browser;
use crate::error::{Error, Result, chain};
use crate::page::Page;

/// How a context is made (`Target.createBrowserContext`); each `None` is left to the browser.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextOptions {
    /// The proxy every request of the context goes to: `scheme://host:port`.
    pub proxy_server: Option<String>,
    /// What goes around the proxy. Chrome sends loopback addresses around any proxy unless told
    /// `<-loopback>`.
    pub proxy_bypass_list: Option<String>,
    /// The context goes with the connection that made it.
    pub dispose_on_detach: Option<bool>,
}

impl ContextOptions {
    fn params(&self) -> CreateBrowserContextParams {
        CreateBrowserContextParams {
            dispose_on_detach: self.dispose_on_detach,
            proxy_server: self.proxy_server.clone(),
            proxy_bypass_list: self.proxy_bypass_list.clone(),
            ..Default::default()
        }
    }
}

/// A permission a page may be granted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// The geolocation API.
    Geolocation,
}

impl Permission {
    fn cdp(self) -> PermissionType {
        match self {
            Permission::Geolocation => PermissionType::Geolocation,
        }
    }
}

/// `Browser.grantPermissions`, for which chromey has no type.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GrantPermissions {
    permissions: Vec<PermissionType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    browser_context_id: Option<BrowserContextId>,
}

#[derive(Debug, Deserialize)]
struct GrantPermissionsReturns {}

impl Method for GrantPermissions {
    fn identifier(&self) -> MethodId {
        "Browser.grantPermissions".into()
    }
}

impl Command for GrantPermissions {
    type Response = GrantPermissionsReturns;
}

/// One browser context. Disposed explicitly, or from `Drop` in the background; holding it keeps the
/// connection open.
#[derive(Debug)]
pub struct Context {
    browser: Browser,
    id: Option<BrowserContextId>,
}

impl Context {
    pub(crate) async fn create(browser: &Browser, options: ContextOptions) -> Result<Context> {
        let id = browser.call(options.params()).await?.browser_context_id;
        Ok(Context {
            browser: browser.clone(),
            id: Some(id),
        })
    }

    /// The browser the context is in.
    pub fn browser(&self) -> &Browser {
        &self.browser
    }

    fn id(&self) -> Option<BrowserContextId> {
        self.id.clone()
    }

    /// A new page in the context, on `about:blank`.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Target.createTarget`,
    /// [`Error::Refused`] when it refuses it.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use cdp_pilot::{Browser, ContextOptions};
    ///
    /// # async fn example(browser: Browser) -> cdp_pilot::Result<()> {
    /// let context = browser.new_context(ContextOptions::default()).await?;
    /// let page = context.new_page().await?;
    /// page.goto("https://example.com/").await?.loaded().await?;
    /// let title: String = page.evaluate("document.title").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn new_page(&self) -> Result<Page> {
        let mut target = CreateTargetParams::new("about:blank");
        target.browser_context_id = self.id();
        let page = self
            .browser
            .cdp()
            .new_page(target)
            .await
            .map_err(|e| self.browser.noted("Target.createTarget", e.into()))?;
        Page::new(page, self.browser.clone()).await
    }

    /// Put `cookies` into the context (`Storage.setCookies`), on top of those it has.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Storage.setCookies`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn set_cookies(&self, cookies: &[SetCookie]) -> Result<()> {
        let mut params = SetCookiesParams::new(cookies.iter().map(SetCookie::cdp).collect());
        params.browser_context_id = self.id();
        self.browser.call(params).await.map(|_| ())
    }

    /// Every cookie the context holds (`Storage.getCookies`).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Storage.getCookies`,
    /// [`Error::Refused`] when it refuses it.
    pub async fn cookies(&self) -> Result<Vec<Cookie>> {
        let params = GetCookiesParams {
            browser_context_id: self.id(),
        };
        Ok(self
            .browser
            .call(params)
            .await?
            .cookies
            .iter()
            .map(Cookie::from_cdp)
            .collect())
    }

    /// Grant `permissions` to every origin of the context, and deny it the others.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Browser.grantPermissions`, [`Error::Refused`] when it refuses it.
    pub async fn grant_permissions(&self, permissions: &[Permission]) -> Result<()> {
        let grant = GrantPermissions {
            permissions: permissions.iter().map(|p| p.cdp()).collect(),
            browser_context_id: self.id(),
        };
        self.browser.call(grant).await.map(|_| ())
    }

    /// Close the context and every page in it.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Target.disposeBrowserContext`, [`Error::Refused`] when it refuses it.
    pub async fn dispose(mut self) -> Result<()> {
        match self.id.take() {
            Some(id) => dispose(&self.browser, id).await,
            None => Ok(()),
        }
    }
}

async fn dispose(browser: &Browser, id: BrowserContextId) -> Result<()> {
    browser
        .cdp()
        .dispose_browser_context(id)
        .await
        .map(|_| ())
        .map_err(|e| browser.noted("Target.disposeBrowserContext", Error::from(e)))
}

impl Drop for Context {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            let browser = self.browser.clone();
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    if let Err(err) = dispose(&browser, id).await {
                        tracing::warn!(error = %chain(&err), "a dropped browser context was not disposed");
                    }
                });
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/context/mod.rs"]
mod tests;
