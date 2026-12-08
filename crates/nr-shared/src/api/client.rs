//! The gateway as a client calls it.

use std::time::Duration;

use serde::de::DeserializeOwned;

use super::{
    CapabilitiesView, ErrorBody, Page, PageQuery, ScrapeRequest, TaskDetail, TaskView, paths,
};
use crate::model::{ProxySeed, TaskId, is_valid_seed_id};
use crate::proxy_pool::{ProxyState, ProxyStatus};

/// Time allowed for a quick call (a task's status, the capabilities, the proxy seeds).
const CONTROL_TIMEOUT: Duration = Duration::from_secs(30);
/// Slack on top of the time a sync scrape may run.
const SYNC_SLACK: Duration = Duration::from_secs(60);
/// How long a connection to the gateway is tried.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// An answer, decoded, with the text it was read from.
#[derive(Debug, Clone)]
pub struct Reply<T> {
    /// The body as the gateway sent it.
    pub raw: String,
    /// The body decoded.
    pub body: T,
}

/// Why a call to the gateway did not give the answer asked for.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The call did not complete.
    #[error("request to {base} failed")]
    Transport {
        /// The gateway's address.
        base: String,
        /// What failed (`is_timeout` tells a call that ran out of time).
        #[source]
        source: reqwest::Error,
    },
    /// The gateway answered with a failure.
    #[error("{message}")]
    Api {
        /// The HTTP status.
        status: u16,
        /// The error's `code` (`http_<status>` for an answer with none).
        code: String,
        /// The error's `message`.
        message: String,
    },
    /// A success whose body is not the model's.
    #[error("unexpected response from the API ({status})")]
    Invalid {
        /// The HTTP status.
        status: u16,
        /// Why the body does not read.
        #[source]
        source: serde_json::Error,
    },
    /// A storage key or a seed id that would make the call another route's
    /// ([`paths::is_blob_key`], [`is_valid_seed_id`]): nothing was sent.
    #[error("invalid {what} {value:?}")]
    Argument {
        /// What it was given as (`storage key`, `proxy id`).
        what: &'static str,
        /// The value as given.
        value: String,
    },
}

/// The gateway's client: one per process, its connections reused across polls and blob downloads.
#[derive(Debug, Clone)]
pub struct GatewayClient {
    http: reqwest::Client,
    base: String,
}

impl GatewayClient {
    /// A client of the gateway at `base` (`http(s)://host[:port][/prefix]`), naming itself
    /// `user_agent`.
    ///
    /// # Errors
    /// When the client cannot be built (its TLS backend cannot start).
    pub fn new(base: &str, user_agent: &str) -> reqwest::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(CONNECT_TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            base: paths::base(base).to_string(),
        })
    }

    /// The gateway's address, with no slash at its end.
    pub fn base(&self) -> &str {
        &self.base
    }

    /// `POST /v1/scrape`.
    ///
    /// # Errors
    /// [`ClientError::Api`] for an answer that is no task; the other variants as for every call.
    pub async fn scrape(
        &self,
        body: &ScrapeRequest,
        task_timeout: Option<Duration>,
    ) -> Result<Reply<TaskView>, ClientError> {
        let wait = match task_timeout {
            Some(task) => task + SYNC_SLACK,
            None => CONTROL_TIMEOUT,
        };
        let resp = self
            .send(
                self.request(reqwest::Method::POST, paths::SCRAPE)
                    .json(body)
                    .timeout(wait),
            )
            .await?;
        self.task_reply(resp).await
    }

    /// `GET /v1/tasks/{id}`: its status, and for a finished task its artifacts.
    ///
    /// # Errors
    /// As every call.
    pub async fn task(&self, id: TaskId) -> Result<Reply<TaskView>, ClientError> {
        let resp = self
            .send(self.control(reqwest::Method::GET, &paths::task(id)))
            .await?;
        self.task_reply(resp).await
    }

    /// `GET /v1/tasks/{id}/detail`.
    ///
    /// # Errors
    /// As every call.
    pub async fn task_detail(&self, id: TaskId) -> Result<Reply<TaskDetail>, ClientError> {
        let resp = self
            .send(self.control(reqwest::Method::GET, &paths::task_detail(id)))
            .await?;
        self.json_reply(resp).await
    }

    /// `GET /v1/blobs/{key}`, not read yet: the caller streams the body of the answer, which is a
    /// success.
    ///
    /// # Errors
    /// [`ClientError::Argument`] for a key of another shape; the other variants as for every call.
    pub async fn blob(&self, key: &str) -> Result<reqwest::Response, ClientError> {
        if !paths::is_blob_key(key) {
            return Err(argument("storage key", key));
        }
        let resp = self
            .send(self.request(reqwest::Method::GET, &paths::blob(key)))
            .await?;
        if resp.status().is_success() {
            return Ok(resp);
        }
        let status = resp.status().as_u16();
        let raw = self.text(resp).await?;
        Err(api_error(status, &raw))
    }

    /// `GET /v1/capabilities`.
    ///
    /// # Errors
    /// As every call.
    pub async fn capabilities(&self) -> Result<Reply<CapabilitiesView>, ClientError> {
        let resp = self
            .send(self.control(reqwest::Method::GET, paths::CAPABILITIES))
            .await?;
        self.json_reply(resp).await
    }

    /// `GET /v1/proxies`: the page of seeds `query` asks for.
    ///
    /// # Errors
    /// As every call.
    pub async fn proxies(
        &self,
        query: &PageQuery,
    ) -> Result<Reply<Page<ProxyStatus>>, ClientError> {
        let resp = self
            .send(
                self.control(reqwest::Method::GET, paths::PROXIES)
                    .query(query),
            )
            .await?;
        self.json_reply(resp).await
    }

    /// `GET /v1/proxies/{id}`.
    ///
    /// # Errors
    /// [`ClientError::Argument`] for an id the API refuses; the other variants as for every call.
    pub async fn proxy(&self, id: &str) -> Result<Reply<ProxyStatus>, ClientError> {
        seed_id(id)?;
        let resp = self
            .send(self.control(reqwest::Method::GET, &paths::proxy(id)))
            .await?;
        self.json_reply(resp).await
    }

    /// `POST /v1/proxies`: 201 with the stored seed, not checked yet.
    ///
    /// # Errors
    /// As every call.
    pub async fn add_proxy(&self, seed: &ProxySeed) -> Result<Reply<ProxyState>, ClientError> {
        let resp = self
            .send(
                self.control(reqwest::Method::POST, paths::PROXIES)
                    .json(seed),
            )
            .await?;
        self.json_reply(resp).await
    }

    /// `DELETE /v1/proxies/{id}`: 204, or 404 as an error.
    ///
    /// # Errors
    /// [`ClientError::Argument`] for an id the API refuses; the other variants as for every call.
    pub async fn remove_proxy(&self, id: &str) -> Result<(), ClientError> {
        seed_id(id)?;
        let resp = self
            .send(self.control(reqwest::Method::DELETE, &paths::proxy(id)))
            .await?;
        let status = resp.status().as_u16();
        let raw = self.text(resp).await?;
        if (200..300).contains(&status) {
            Ok(())
        } else {
            Err(api_error(status, &raw))
        }
    }

    /// `GET /healthz` (liveness): the answer's text.
    ///
    /// # Errors
    /// As every call.
    pub async fn health(&self) -> Result<String, ClientError> {
        let resp = self
            .send(self.control(reqwest::Method::GET, paths::HEALTH))
            .await?;
        let status = resp.status().as_u16();
        let raw = self.text(resp).await?;
        if (200..300).contains(&status) {
            Ok(raw.trim().to_string())
        } else {
            Err(api_error(status, &raw))
        }
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(method, format!("{}{path}", self.base))
    }

    fn control(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.request(method, path).timeout(CONTROL_TIMEOUT)
    }

    async fn send(&self, rb: reqwest::RequestBuilder) -> Result<reqwest::Response, ClientError> {
        rb.send().await.map_err(|e| self.transport(e))
    }

    /// The text of `resp`'s body; a failure to read it is a transport's.
    async fn text(&self, resp: reqwest::Response) -> Result<String, ClientError> {
        resp.text().await.map_err(|e| self.transport(e))
    }

    async fn task_reply(&self, resp: reqwest::Response) -> Result<Reply<TaskView>, ClientError> {
        let status = resp.status().as_u16();
        let raw = self.text(resp).await?;
        // A sync scrape that failed carries a task view with a failure status.
        match serde_json::from_str::<TaskView>(&raw) {
            Ok(body) => Ok(Reply { raw, body }),
            Err(source) if (200..300).contains(&status) => {
                Err(ClientError::Invalid { status, source })
            }
            Err(_) => Err(api_error(status, &raw)),
        }
    }

    async fn json_reply<T: DeserializeOwned>(
        &self,
        resp: reqwest::Response,
    ) -> Result<Reply<T>, ClientError> {
        let status = resp.status().as_u16();
        let raw = self.text(resp).await?;
        if !(200..300).contains(&status) {
            return Err(api_error(status, &raw));
        }
        let body =
            serde_json::from_str(&raw).map_err(|source| ClientError::Invalid { status, source })?;
        Ok(Reply { raw, body })
    }

    /// A call that did not complete.
    pub fn transport(&self, source: reqwest::Error) -> ClientError {
        ClientError::Transport {
            base: self.base.clone(),
            source,
        }
    }
}

/// `id` when it is a seed id the API takes.
fn seed_id(id: &str) -> Result<(), ClientError> {
    if is_valid_seed_id(id) {
        Ok(())
    } else {
        Err(argument("proxy id", id))
    }
}

fn argument(what: &'static str, value: &str) -> ClientError {
    ClientError::Argument {
        what,
        value: value.to_string(),
    }
}

/// A failure answer as [`ClientError::Api`].
pub fn api_error(status: u16, raw: &str) -> ClientError {
    if let Ok(body) = serde_json::from_str::<ErrorBody>(raw) {
        ClientError::Api {
            status,
            code: body.error.code,
            message: body.error.message,
        }
    } else {
        let snippet: String = raw.trim().chars().take(200).collect();
        let message = if snippet.is_empty() {
            format!("HTTP {status}")
        } else {
            format!("HTTP {status}: {snippet}")
        };
        ClientError::Api {
            status,
            code: format!("http_{status}"),
            message,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/api/client.rs"]
mod tests;
