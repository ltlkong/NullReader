use std::io::Write;

use http::HeaderValue;

use super::*;

const JSON: &[u8] = b"{\"continuation\":\"from-the-first-part-2\"}";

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
    let plain = decoded("https://a.example/", &HeaderMap::new(), Some(JSON)).unwrap();
    assert!(matches!(plain, Cow::Borrowed(b) if b == JSON));
    let identity = decoded("https://a.example/", &encoded("identity"), Some(JSON)).unwrap();
    assert!(matches!(identity, Cow::Borrowed(b) if b == JSON));
    assert!(decoded("https://a.example/", &encoded("gzip"), None).is_none());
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
        let got = decoded("https://a.example/", &encoded(coding), Some(&body));
        assert_eq!(got.as_deref(), Some(JSON), "{coding}");
    }
}

#[test]
fn codings_are_undone_the_last_applied_first() {
    let body = br(&gzip(JSON));
    let got = decoded("https://a.example/", &encoded("gzip, br"), Some(&body));
    assert_eq!(got.as_deref(), Some(JSON));
}

#[test]
fn a_body_that_does_not_decode_carries_nothing() {
    let url = "https://a.example/";
    assert!(decoded(url, &encoded("gzip"), Some(b"not gzip at all")).is_none());
    assert!(decoded(url, &encoded("br"), Some(b"\xff\xff\xff\xff")).is_none());
    assert!(decoded(url, &encoded("compress"), Some(JSON)).is_none());
}
