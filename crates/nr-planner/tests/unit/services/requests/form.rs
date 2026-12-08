use axum::body::Body;
use axum::extract::FromRequest;
use axum::http::Request;

use super::*;

const BOUNDARY: &str = "nr-form";

/// A part of a form: its name, its file name and type (a file's), and its value.
struct Part<'a> {
    name: &'a str,
    file: Option<(&'a str, &'a str)>,
    value: &'a [u8],
}

fn part<'a>(name: &'a str, value: &'a str) -> Part<'a> {
    Part {
        name,
        file: None,
        value: value.as_bytes(),
    }
}

fn file<'a>(name: &'a str, content_type: &'a str, value: &'a [u8]) -> Part<'a> {
    Part {
        name: FILE_PART,
        file: Some((name, content_type)),
        value,
    }
}

/// The form of `parts`, read as the route reads it.
async fn read_form(parts: &[Part<'_>]) -> Result<ParseForm, ApiError> {
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        let disposition = match part.file {
            Some((file_name, _)) => format!(
                "Content-Disposition: form-data; name=\"{}\"; filename=\"{file_name}\"\r\n",
                part.name
            ),
            None => format!("Content-Disposition: form-data; name=\"{}\"\r\n", part.name),
        };
        body.extend_from_slice(disposition.as_bytes());
        if let Some((_, content_type)) = part.file {
            body.extend_from_slice(format!("Content-Type: {content_type}\r\n").as_bytes());
        }
        body.extend_from_slice(b"\r\n");
        body.extend_from_slice(part.value);
        body.extend_from_slice(b"\r\n");
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    let req = Request::post("/v1/parse")
        .header(
            "content-type",
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(body))
        .unwrap();
    read(Multipart::from_request(req, &()).await).await
}

#[tokio::test]
async fn a_form_gives_its_file_and_what_it_asks() {
    let form = read_form(&[
        file("report.docx", "application/octet-stream", b"PK\x03\x04"),
        part("formats", "text-a"),
        part("formats", "text-b"),
        part("sync", "false"),
        part("timeout_ms", "60000"),
    ])
    .await
    .unwrap();
    assert_eq!(&form.file.bytes[..], b"PK\x03\x04");
    assert_eq!(form.file.name.as_deref(), Some("report.docx"));
    assert_eq!(
        form.file.content_type.as_deref(),
        Some("application/octet-stream")
    );
    assert_eq!(
        (form.formats, form.sync, form.timeout_ms),
        (
            vec![
                Format::parse("text-a").unwrap(),
                Format::parse("text-b").unwrap()
            ],
            false,
            Some(60_000),
        )
    );
    // Left out: no format (the default's), sync, no time of its own.
    let form = read_form(&[file("a.txt", "text/plain; charset=utf-8", b"hi")])
        .await
        .unwrap();
    assert_eq!(
        (form.formats, form.sync, form.timeout_ms),
        (Vec::new(), true, None)
    );
}

#[tokio::test]
async fn a_form_is_read_strictly() {
    let doc = || file("a.txt", "text/plain", b"hi");
    for (parts, said) in [
        (
            vec![doc(), part("url", "https://a.example/")],
            "the form has a part \"url\" it does not take: it takes file, formats, sync and \
             timeout_ms",
        ),
        (vec![part("formats", "text-a")], "the form has no file part"),
        (vec![doc(), doc()], "the form has more than one file part"),
        (
            vec![doc(), part("sync", "true"), part("sync", "false")],
            "the form has more than one sync part",
        ),
        (
            vec![doc(), part("sync", "yes")],
            "sync is true or false, not \"yes\"",
        ),
        (
            vec![doc(), part("timeout_ms", "a minute")],
            "timeout_ms is a whole number of milliseconds, not \"a minute\"",
        ),
    ] {
        let refused = read_form(&parts).await.unwrap_err();
        assert_eq!(
            (refused.status, refused.code, refused.message.as_str()),
            (StatusCode::BAD_REQUEST, "invalid_body", said)
        );
    }
}

#[tokio::test]
async fn a_body_that_is_no_form_is_refused_by_its_type() {
    let req = Request::post("/v1/parse")
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let refused = read(Multipart::from_request(req, &()).await)
        .await
        .unwrap_err();
    assert_eq!(
        (refused.status, refused.code),
        (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type")
    );
}
