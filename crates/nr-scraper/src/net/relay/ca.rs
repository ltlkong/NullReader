//! The relay's certificate authority and address, shared by every render.

use std::net::{IpAddr, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::Arc;

use http_mitm_proxy::MitmProxy;
use http_mitm_proxy::moka::sync::Cache;
use rcgen::{Issuer, KeyPair};
use serde::Deserialize;

use crate::engine::live::DocumentResponse;
use crate::engine::requests::PagePolicy;
use crate::interfaces::Traffic;
use crate::interfaces::tool::ToolError;
use crate::net::accept::BrowserAddress;

use super::Document;
use super::proxy::{self, OpenRelay};
use crate::interfaces::tool::HttpSession;

/// Leaf certificates kept, one per host the pages tunnel to.
const LEAF_CACHE: u64 = 4096;

/// `light.relay` as written in the file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RelayConfig {
    /// This scraper's address as the renderer reaches it.
    pub host: String,
    /// The CA certificate (PEM) the renderer is told to trust.
    pub ca_cert: PathBuf,
    /// Its private key (PEM), which signs a leaf certificate per host.
    pub ca_key: PathBuf,
}

pub(super) type Mitm = MitmProxy<Issuer<'static, KeyPair>>;

/// Opens a relay per render.
pub(crate) struct Relay {
    mitm: Arc<Mitm>,
    host: IpAddr,
    /// The renderer's address, which a render's relay takes connections from alone.
    renderer: BrowserAddress,
}

impl Relay {
    /// Read the CA files and resolve the address; each render's relay takes connections from
    /// `renderer` alone.
    pub(crate) fn load(cfg: &RelayConfig, renderer: BrowserAddress) -> Result<Self, ToolError> {
        let read = |path: &PathBuf| {
            std::fs::read_to_string(path).map_err(|e| {
                ToolError::because(format!("light.relay: cannot read {}", path.display()), e)
            })
        };
        let host = (cfg.host.as_str(), 0)
            .to_socket_addrs()
            .map_err(|e| {
                ToolError::because(
                    format!("light.relay.host {:?} does not resolve", cfg.host),
                    e,
                )
            })?
            .next()
            .ok_or_else(|| {
                ToolError::new(format!("light.relay.host {:?} has no address", cfg.host))
            })?
            .ip();
        Self::new(host, &read(&cfg.ca_cert)?, &read(&cfg.ca_key)?, renderer)
    }

    pub(crate) fn new(
        host: IpAddr,
        ca_cert_pem: &str,
        ca_key_pem: &str,
        renderer: BrowserAddress,
    ) -> Result<Self, ToolError> {
        let key = KeyPair::from_pem(ca_key_pem)
            .map_err(|e| ToolError::because("light.relay.ca_key", e))?;
        let issuer = Issuer::from_ca_cert_pem(ca_cert_pem, key)
            .map_err(|e| ToolError::because("light.relay.ca_cert", e))?;
        Ok(Self {
            mitm: Arc::new(MitmProxy::new(Some(issuer), Some(Cache::new(LEAF_CACHE)))),
            host,
            renderer,
        })
    }

    /// A relay for one render, answering from `session` and `document`, a request's upload bounded
    /// by the step's `traffic` left.
    #[expect(
        clippy::too_many_arguments,
        reason = "a render's parts, each its own: no group of them travels together"
    )]
    pub(crate) async fn open(
        &self,
        session: Arc<dyn HttpSession>,
        context: String,
        exit: Option<&str>,
        document: Document,
        landed: DocumentResponse,
        policy: Arc<PagePolicy>,
        traffic: Traffic,
    ) -> std::io::Result<OpenRelay> {
        proxy::open(
            self.mitm.clone(),
            self.host,
            self.renderer.clone(),
            session,
            traffic,
            context,
            exit,
            document,
            landed,
            policy,
        )
        .await
    }
}
