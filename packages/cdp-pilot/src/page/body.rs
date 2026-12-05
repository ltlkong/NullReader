//! The body of a reply a page already received, read from the browser when the caller asks for it.

use base64::prelude::{BASE64_STANDARD, Engine as _};
use bytes::Bytes;
use chromey::cdp::browser_protocol::network::{GetResponseBodyParams, RequestId};

use super::Page;
use super::session::Session;
use crate::error::{Error, Result};

impl Page {
    /// The body of the reply to the page's request `id`, while the browser still holds it.
    ///
    /// # Errors
    /// [`Error::Refused`] when the browser no longer holds the body, or holds none for `id`.
    pub async fn reply_body(&self, id: &str) -> Result<Bytes> {
        let params = GetResponseBodyParams::new(RequestId::from(id.to_string()));
        let reply = self.session.call(params).await?;
        if reply.base64_encoded {
            BASE64_STANDARD
                .decode(reply.body.as_bytes())
                .map(Bytes::from)
                .map_err(|e| Error::Other(format!("reply body: {e}")))
        } else {
            Ok(Bytes::from(reply.body.into_bytes()))
        }
    }
}
