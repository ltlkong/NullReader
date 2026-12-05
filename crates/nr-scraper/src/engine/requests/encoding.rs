//! A request's body as its page meant it: read as its `Content-Encoding` says.

use std::borrow::Cow;
use std::io::{self, Read};

use http::HeaderMap;
use http::header::CONTENT_ENCODING;
use nr_shared::error::chain;

/// The body a request carries, decoded by the codings its `Content-Encoding` lists, the last
/// applied first.
pub(super) fn decoded<'a>(
    url: &str,
    headers: &HeaderMap,
    body: Option<&'a [u8]>,
) -> Option<Cow<'a, [u8]>> {
    let body = body?;
    let codings: Vec<String> = headers
        .get_all(CONTENT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .map(|c| c.trim().to_ascii_lowercase())
        .filter(|c| !c.is_empty() && c != "identity")
        .collect();
    let mut decoded = Cow::Borrowed(body);
    for coding in codings.iter().rev() {
        match decode(coding, &decoded) {
            Ok(bytes) => decoded = Cow::Owned(bytes),
            Err(why) => {
                tracing::debug!(url, coding = %coding, error = %chain(&why), "a request's body did not decode: it carries no values");
                return None;
            }
        }
    }
    Some(decoded)
}

/// `body` decoded from one content coding.
fn decode(coding: &str, body: &[u8]) -> io::Result<Vec<u8>> {
    let mut out = Vec::new();
    match coding {
        "gzip" | "x-gzip" => flate2::read::GzDecoder::new(body).read_to_end(&mut out)?,
        // HTTP's `deflate` is the zlib format (RFC 9110, 8.4.1.2).
        "deflate" => flate2::read::ZlibDecoder::new(body).read_to_end(&mut out)?,
        "br" => brotli::Decompressor::new(body, 4096).read_to_end(&mut out)?,
        "zstd" => zstd::stream::read::Decoder::new(body)?.read_to_end(&mut out)?,
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("a content coding not known: {other}"),
            ));
        }
    };
    Ok(out)
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/requests/encoding.rs"]
mod tests;
