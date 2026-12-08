//! Browser contexts: each its own cookies, storage, cache and proxy, like a separate profile, and
//! the pages opened in one.

mod cookies;
mod window;

use chromey::cdp::browser_protocol::browser::{
    BrowserContextId, PermissionDescriptor, PermissionSetting, SetPermissionParams,
};
use chromey::cdp::browser_protocol::storage::{GetCookiesParams, SetCookiesParams};
use chromey::cdp::browser_protocol::target::{
    CreateBrowserContextParams, CreateTargetParams, DisposeBrowserContextParams,
    GetBrowserContextsParams,
};
pub use self::cookies::{Cookie, SameSite, SetCookie};
pub use self::window::Window;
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
    /// Its name in the Permissions API.
    fn name(self) -> &'static str {
        match self {
            Permission::Geolocation => "geolocation",
        }
    }
}

/// A context's id in its browser, the same over every connection to it: what disposes a context its
/// connection was lost under ([`Browser::dispose_context`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextId(BrowserContextId);

impl Browser {
    /// Dispose the context `id`, made over another connection to this browser, for a browser that
    /// keeps a context past the connection that made it. A browser that holds no such context any
    /// more (it went with that connection, or the browser started again) has nothing to dispose.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Target.disposeBrowserContext` or `Target.getBrowserContexts`, [`Error::Refused`] when it
    /// refuses to dispose a context it holds.
    pub async fn dispose_context(&self, id: &ContextId) -> Result<()> {
        let refused = match self
            .call(DisposeBrowserContextParams::new(id.0.clone()))
            .await
        {
            Ok(_) => return Ok(()),
            Err(refused @ Error::Refused { .. }) => refused,
            Err(err) => return Err(err),
        };
        let held = self.call(GetBrowserContextsParams::default()).await?;
        if held.browser_context_ids.contains(&id.0) {
            return Err(refused);
        }
        Ok(())
    }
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

    /// Its id in its browser, to dispose it over another connection when its own was lost.
    pub fn context_id(&self) -> ContextId {
        ContextId(
            self.id
                .clone()
                .expect("a context has its id until it is disposed"),
        )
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
        self.open(self.target()).await
    }

    /// A new page in a window of its own, on `about:blank`: the window made with the bounds
    /// `window` gives (`Target.createTarget`'s `newWindow`), and the page told it has the focus
    /// (`Emulation.setFocusEmulationEnabled`), as a person's window in front is, before it is
    /// handed over. Left to itself, a page in a window the browser's focus is not on reads
    /// `document.hasFocus()` false.
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement `Target.createTarget`
    /// or `Emulation.setFocusEmulationEnabled`, [`Error::Refused`] when it refuses either.
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use cdp_pilot::{Context, Window};
    ///
    /// # async fn example(context: Context) -> cdp_pilot::Result<()> {
    /// let page = context
    ///     .new_window(Window::sized(1611, 934).at(137, 61))
    ///     .await?;
    /// page.goto("https://example.com/").await?.loaded().await?;
    /// let focused: bool = page.evaluate("document.hasFocus()").await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn new_window(&self, window: Window) -> Result<Page> {
        let mut target = self.target();
        window.bound(&mut target);
        let page = self.open(target).await?;
        page.emulate_focus().await?;
        Ok(page)
    }

    /// `about:blank` in the context.
    fn target(&self) -> CreateTargetParams {
        let mut target = CreateTargetParams::new("about:blank");
        target.browser_context_id = self.id();
        target
    }

    async fn open(&self, target: CreateTargetParams) -> Result<Page> {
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

    /// Grant `permission` to every origin of the context (`Browser.setPermission`), leaving every
    /// other permission as a new context has it. `Browser.grantPermissions` would deny every
    /// permission it is not given, and a page would read notifications denied, as no browser
    /// shows them before its person was asked (measured on Chrome 158: a new context reads them
    /// `default`, `prompt` to a query).
    ///
    /// # Errors
    /// [`Error::Transport`] when the connection is gone, [`Error::Timeout`] when the browser does
    /// not answer in time, [`Error::Unsupported`] when it does not implement
    /// `Browser.setPermission`, [`Error::Refused`] when it refuses it.
    pub async fn grant(&self, permission: Permission) -> Result<()> {
        self.browser
            .call(granted(permission, self.id()))
            .await
            .map(|_| ())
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

/// `permission` granted to every origin of the context `id` (the browser's default context when
/// none).
fn granted(permission: Permission, id: Option<BrowserContextId>) -> SetPermissionParams {
    let mut params = SetPermissionParams::new(
        PermissionDescriptor::new(permission.name()),
        PermissionSetting::Granted,
    );
    params.browser_context_id = id;
    params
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
