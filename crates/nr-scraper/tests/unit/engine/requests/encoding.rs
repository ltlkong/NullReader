use std::io::Write;

use http::HeaderValue;

use super::*;

const JSON: &[u8] = b"{\"continuation\":\"from-the-first-part-2\"}";

/// The most of a body read, as the judge's limits give it.
const MOST: usize = 2 * 1024 * 1024;

fn encoded(coding: &str) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(CONTENT_ENCODING, HeaderValue::from_str(coding).unwrap());
    headers
}

fn gzip(body: &[u8]) -> Vec<u8> {
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(body).unwrap();
    gz.finish().unwrap()
}

fn br(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut br = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
        br.write_all(body).unwrap();
    }
    out
}

#[test]
fn a_body_with_no_coding_is_as_sent_and_none_is_none() {
    let plain = decoded("https://a.example/", &HeaderMap::new(), Some(JSON), MOST).unwrap();
    assert!(matches!(plain, Cow::Borrowed(b) if b == JSON));
    let identity = decoded("https://a.example/", &encoded("identity"), Some(JSON), MOST).unwrap();
    assert!(matches!(identity, Cow::Borrowed(b) if b == JSON));
    assert!(decoded("https://a.example/", &encoded("gzip"), None, MOST).is_none());
}

#[test]
fn each_coding_is_decoded() {
    let deflate = {
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        z.write_all(JSON).unwrap();
        z.finish().unwrap()
    };
    let zstd = zstd::encode_all(JSON, 3).unwrap();
    for (coding, body) in [
        ("gzip", gzip(JSON)),
        ("GZIP", gzip(JSON)),
        ("deflate", deflate),
        ("br", br(JSON)),
        ("zstd", zstd),
    ] {
        let got = decoded("https://a.example/", &encoded(coding), Some(&body), MOST);
        assert_eq!(got.as_deref(), Some(JSON), "{coding}");
    }
}

#[test]
fn codings_are_undone_the_last_applied_first() {
    let body = br(&gzip(JSON));
    let got = decoded(
        "https://a.example/",
        &encoded("gzip, br"),
        Some(&body),
        MOST,
    );
    assert_eq!(got.as_deref(), Some(JSON));
}

#[test]
fn a_body_that_does_not_decode_carries_nothing() {
    let url = "https://a.example/";
    assert!(decoded(url, &encoded("gzip"), Some(b"not gzip at all"), MOST).is_none());
    assert!(decoded(url, &encoded("br"), Some(b"\xff\xff\xff\xff"), MOST).is_none());
    assert!(decoded(url, &encoded("compress"), Some(JSON), MOST).is_none());
}

#[test]
fn a_body_is_decoded_no_further_than_the_most_read_and_past_it_carries_nothing() {
    let url = "https://a.example/";
    // A small body that inflates far past what is read.
    let bomb = gzip(&vec![b'a'; 4 * MOST]);
    assert!(bomb.len() < MOST / 4, "{}", bomb.len());
    assert!(decoded(url, &encoded("gzip"), Some(&bomb), MOST).is_none());
    assert!(decoded(url, &encoded("gzip"), Some(&gzip(JSON)), JSON.len() - 1).is_none());
    assert_eq!(
        decoded(url, &encoded("gzip"), Some(&gzip(JSON)), JSON.len()).as_deref(),
        Some(JSON)
    );
    // As sent, too.
    assert!(decoded(url, &HeaderMap::new(), Some(JSON), JSON.len() - 1).is_none());
    assert_eq!(
        decoded(url, &HeaderMap::new(), Some(JSON), JSON.len()).as_deref(),
        Some(JSON)
    );
}
