//! `markdown` of a file that is no page: a document by the package's one writer, JSON by its shape,
//! a text or Markdown file as it is.

use bytes::Bytes;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::*;
use nr_shared::model::{ContentKind, Format};

fn url() -> Url {
    Url::parse("https://site.example/files/prices").unwrap()
}

fn markdown(body: &[u8], kind: &str, charset: Option<&str>) -> Result<String, ParseError> {
    of_file(
        body,
        kind,
        charset,
        Some(&url()),
        &Stop::new(CancellationToken::new()),
    )
}

#[test]
fn a_text_or_markdown_file_is_written_as_it_is_by_its_charset() {
    assert_eq!(
        markdown(b"caf\xe9 au lait\n", "text", Some("windows-1252")).unwrap(),
        "café au lait\n"
    );
    assert_eq!(
        markdown(b"# Notes\n\n*as written*\n", "md", None).unwrap(),
        "# Notes\n\n*as written*\n"
    );
}

#[test]
fn a_file_of_text_is_read_by_its_charset_never_by_a_meta_it_holds() {
    let markdown_file = "```html\n<meta charset=\"iso-8859-1\">\n```\n\nCafé\n";
    assert_eq!(
        markdown(markdown_file.as_bytes(), "md", None).unwrap(),
        markdown_file
    );
    let written = markdown(
        "{\"snippet\": \"<meta charset='windows-1252'>\", \"name\": \"Café\"}".as_bytes(),
        "json",
        None,
    )
    .unwrap();
    assert!(written.contains("- **name**: Café"), "{written:?}");
}

#[test]
fn a_csv_is_read_by_its_charset() {
    // windows-1251 for Чай, which is no UTF-8, and windows-1252 reads as ×àé.
    let written = markdown(b"tea,price\n\xD7\xE0\xE9,4\n", "csv", Some("windows-1251")).unwrap();
    assert!(
        written.ends_with("| tea | price |\n| --- | --- |\n| Чай | 4 |"),
        "{written:?}"
    );
}

#[test]
fn a_document_opens_with_its_glance() {
    let written = markdown(b"tea,price\ngreen,4\nblack,5\n", "csv", None).unwrap();
    assert!(
        written.starts_with("---\nurl: https://site.example/files/prices\n"),
        "{written:?}"
    );
    assert!(
        written.ends_with("| tea | price |\n| --- | --- |\n| green | 4 |\n| black | 5 |"),
        "{written:?}"
    );
}

#[test]
fn a_json_file_is_written_by_its_shape_with_its_links_by_reference() {
    let written = markdown(
        br#"{"name": "green", "page": "https://site.example/green"}"#,
        "json",
        None,
    )
    .unwrap();
    assert!(written.starts_with("---\nurl: "), "{written:?}");
    assert!(
        written.ends_with(
            "- **name**: green\n- **page**: [https://site.example/green][1]\n\n---\n\n\
             [1]: https://site.example/green"
        ),
        "{written:?}"
    );
}

#[test]
fn a_file_that_does_not_read_fails_saying_why() {
    let error = markdown(b"no zip archive", "docx", None).unwrap_err();
    assert!(
        matches!(&error, ParseError::Convert(_))
            && nr_shared::error::chain(&error)
                .to_string()
                .starts_with("the document does not read: "),
        "{error:?}"
    );
    let error = markdown(b"{\"name\": ", "json", None).unwrap_err();
    assert!(
        matches!(&error, ParseError::Convert(_))
            && nr_shared::error::chain(&error)
                .to_string()
                .starts_with("the JSON does not read: "),
        "{error:?}"
    );
}

#[tokio::test]
async fn a_told_stop_ends_it_as_canceled_and_writes_nothing() {
    let stop = CancellationToken::new();
    stop.cancel();
    let doc = Document {
        url: Some(url()),
        kind: ContentKind::from_static("rtf"),
        charset: None,
        formats: vec![Format::parse("markdown").unwrap()],
        body: Bytes::from_static(br"{\rtf1\ansi Tea.\par}"),
        snapshots: Vec::new(),
        sheets: Vec::new(),
        pages: crate::page::pages::pages(),
        asked: crate::interfaces::asks::asked(),
        element_traces: crate::interfaces::asks::element_traces(),
        stop: Stop::new(stop),
    };
    let (sink, mut collected) = crate::interfaces::sink::sink();
    let (done, written) = tokio::join!(run(doc, sink), collected.collect());
    assert!(matches!(done, Err(ParseError::Canceled)), "{done:?}");
    assert!(written.is_empty());
}
