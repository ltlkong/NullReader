//! Session bundle format: the manifest as compact JSON, zstd-compressed.

use std::collections::BTreeMap;
use std::io::Read;

use nr_shared::held::{Weigh, weigh};
use serde::{Deserialize, Serialize};

use super::SessionCapture;
use super::{AskedByOrigin, BrowserIdentity, Cookie, Hint};

const ZSTD_LEVEL: i32 = 3;

/// Why a bundle could not be packed or unpacked.
#[derive(Debug, thiserror::Error)]
pub enum BundleError {
    /// Compressing or decompressing failed (a bundle that is not zstd).
    #[error("bundle io")]
    Io(#[from] std::io::Error),
    /// The manifest could not be written or read as JSON.
    #[error("bundle manifest")]
    Manifest(#[from] serde_json::Error),
    /// The bundle inflates beyond this many bytes.
    #[error("bundle exceeds {0} bytes once decompressed")]
    TooLarge(u64),
}

/// What a bundle holds: the session and who captured it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    /// The origin of the step that captured the session.
    pub origin: String,
    /// The browser that captured the session: who light presents when it reuses it.
    pub identity: BrowserIdentity,
    /// The client hints each origin asked for while the session was captured.
    pub asked_hints: AskedByOrigin,
    /// When it was captured, Unix ms.
    pub created_at_ms: u64,
    /// The session's cookies.
    pub cookies: Vec<Cookie>,
    /// origin -> key -> value.
    pub local_storage: BTreeMap<String, BTreeMap<String, String>>,
}

/// An unpacked bundle: its manifest.
#[derive(Debug, Clone)]
pub struct SessionBundle {
    /// What it holds.
    pub manifest: Manifest,
}

/// What an unpacked bundle weighs as held ([`nr_shared::held::weigh`]).
impl Weigh for SessionBundle {
    fn heap(&self) -> usize {
        self.manifest.heap()
    }
}

impl Weigh for Manifest {
    fn heap(&self) -> usize {
        self.origin.heap()
            + self.identity.heap()
            + self.asked_hints.heap()
            + self.cookies.heap()
            + self.local_storage.heap()
    }
}

impl Weigh for Cookie {
    fn heap(&self) -> usize {
        self.name.heap() + self.value.heap() + self.domain.heap() + self.path.heap()
    }
}

impl Weigh for Hint {
    fn heap(&self) -> usize {
        0
    }
}

impl Weigh for BrowserIdentity {
    fn heap(&self) -> usize {
        let hints = &self.client_hints;
        let brands: usize = hints
            .full_version_list
            .iter()
            .map(|b| b.brand.heap() + b.version.heap())
            .sum();
        let full_version_list = hints.full_version_list.capacity()
            * std::mem::size_of::<super::Brand>()
            + weigh::ALLOCATION
            + brands;
        let (tls, http2) = (&self.transport.tls, &self.transport.http2);
        self.product.heap()
            + self.version.heap()
            + self.platform.heap()
            + self.navigator_platform.heap()
            + self.headers.heap()
            + hints.architecture.heap()
            + hints.bitness.heap()
            + full_version_list
            + hints.model.heap()
            + hints.platform_version.heap()
            + hints.form_factors.heap()
            + tls.ja4_r.heap()
            + tls.groups.heap()
            + http2.settings.heap()
            + http2.pseudo_header_order.heap()
    }
}

impl SessionBundle {
    /// The bundle of the session `capture` holds, captured on `origin` at `created_at_ms` (Unix
    /// ms).
    pub fn new(origin: &str, created_at_ms: u64, capture: SessionCapture) -> Self {
        let SessionCapture {
            identity,
            asked_hints,
            state,
        } = capture;
        Self {
            manifest: Manifest {
                origin: origin.to_string(),
                identity,
                asked_hints,
                created_at_ms,
                cookies: state.cookies,
                local_storage: state.local_storage,
            },
        }
    }

    /// The session's cookies.
    pub fn cookies(&self) -> &[Cookie] {
        &self.manifest.cookies
    }

    /// The bundle as stored: its manifest as compact JSON, zstd-compressed.
    ///
    /// # Errors
    /// [`BundleError::Manifest`] when the manifest cannot be written as JSON.
    pub fn pack(&self) -> Result<Vec<u8>, BundleError> {
        let mut encoder = zstd::stream::write::Encoder::new(Vec::new(), ZSTD_LEVEL)?;
        serde_json::to_writer(&mut encoder, &self.manifest)?;
        Ok(encoder.finish()?)
    }

    /// Unpack, refusing bundles that inflate beyond `max_bytes`.
    ///
    /// # Errors
    /// [`BundleError::Io`] when `data` does not decompress.
    pub fn unpack(data: &[u8], max_bytes: u64) -> Result<Self, BundleError> {
        let decoder = zstd::stream::read::Decoder::new(data)?;
        // One byte past the cap tells "exactly at the limit" from "over it".
        let mut limited = decoder.take(max_bytes + 1);
        let mut raw = Vec::new();
        limited.read_to_end(&mut raw)?;
        if raw.len() as u64 > max_bytes {
            return Err(BundleError::TooLarge(max_bytes));
        }
        Ok(Self {
            manifest: serde_json::from_slice(&raw)?,
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/interfaces/bundle/format.rs"]
mod tests;
