//! A request's body as its page meant it: read as its `Content-Encoding` says.

use std::borrow::Cow;
use std::io::{self, Read};

use http::HeaderMap;
use http::header::CONTENT_ENCODING;
use nr_shared::error::chain;

/// The body a request carries, decoded by the codings its `Content-Encoding` lists, the last
/// applied first. A body that does not decode, or that is, as sent or decoded, longer than `most`
/// bytes, carries no values: it is not decoded past `most`.
pub(super) fn decoded<'a>(
    url: &str,
    headers: &HeaderMap,
    body: Option<&'a [u8]>,
    most: usize,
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
        match decode(coding, &decoded, most) {
            Ok(bytes) => decoded = Cow::Owned(bytes),
            Err(why) => {
                tracing::debug!(url, coding = %coding, error = %chain(&why), "a request's body did not decode: it carries no values");
                return None;
            }
        }
    }
    if decoded.len() > most {
        tracing::debug!(
            url,
            bytes = decoded.len(),
            most,
            "a request's body is longer than is read: it carries no values"
        );
        return None;
    }
    Some(decoded)
}

/// `body` decoded from one content coding, at most `most` bytes of it.
fn decode(coding: &str, body: &[u8], most: usize) -> io::Result<Vec<u8>> {
    let decoder: Box<dyn Read + '_> = match coding {
        "gzip" | "x-gzip" => Box::new(flate2::read::GzDecoder::new(body)),
        // HTTP's `deflate` is the zlib format (RFC 9110, 8.4.1.2).
        "deflate" => Box::new(flate2::read::ZlibDecoder::new(body)),
        "br" => Box::new(brotli::Decompressor::new(body, 4096)),
        "zstd" => Box::new(zstd::stream::read::Decoder::new(body)?),
        other => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("a content coding not known: {other}"),
            ));
        }
    };
    let mut out = Vec::new();
    decoder.take(most as u64 + 1).read_to_end(&mut out)?;
    if out.len() > most {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("it decodes to more than {most} bytes"),
        ));
    }
    Ok(out)
}

#[cfg(test)]
#[path = "../../../tests/unit/engine/requests/encoding.rs"]
mod tests;
