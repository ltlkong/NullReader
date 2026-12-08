//! A document's file read into the tree and written by the one writer: the files are written here,
//! by hand, as the formats spell them, the PDFs in `tests/fixtures/pdf/`.

use url::Url;

use crate::support::events;
use doc_markdown::{DocumentError, DocumentKind, Links, Writing, convert_document};

/// Where the test documents are.
const AT: &str = "https://example.com/docs/teas.rtf";

/// A rich text file: a heading by its outline level, a paragraph with strong and emphasised words,
/// and a paragraph with a link to a relative address.
const RTF: &[u8] = br#"{\rtf1\ansi\deff0
\pard\outlinelevel0 Teas\par
\pard Green tea is {\b strong} and {\i light}.\par
\pard See {\field{\*\fldinst HYPERLINK "next.html"}{\fldrslt the next page}}.\par
}"#;

fn converted(bytes: &[u8], kind: DocumentKind, writing: &Writing<'_>) -> String {
    let url = Url::parse(AT).expect("an address");
    convert_document(bytes, kind, Some(&url), writing).expect("a document that reads")
}

#[test]
fn a_document_is_written_by_the_one_writer() {
    let written = converted(RTF, DocumentKind::Rtf, &Writing::default());
    assert_eq!(
        events(&written),
        [
            "<h1>",
            "text:Teas",
            "</h1>",
            "<p>",
            "text:Green tea is ",
            "<strong>",
            "text:strong",
            "</strong>",
            "text: and ",
            "<em>",
            "text:light",
            "</em>",
            "text:.",
            "</p>",
            "<p>",
            "text:See ",
            "<a https://example.com/docs/next.html>",
            "text:the next page",
            "</a>",
            "text:.",
            "</p>",
        ],
        "read back from {written:?}"
    );
}

#[test]
fn links_by_reference_and_the_glance_are_the_writers() {
    let writing = Writing {
        links: Links::Reference,
        glance: true,
        stop: None,
    };
    let written = converted(RTF, DocumentKind::Rtf, &writing);
    assert!(
        written.starts_with(&format!("---\nurl: {AT}\n")),
        "a glance naming the address in {written:?}"
    );
    assert!(
        written
            .ends_with("See [the next page][1].\n\n---\n\n[1]: https://example.com/docs/next.html"),
        "the link by reference in {written:?}"
    );
}

/// A file with no address (one uploaded): its glance names none and its relative link is written as
/// the file writes it.
#[test]
fn a_file_with_no_address_keeps_its_relative_links_as_written() {
    let writing = Writing {
        links: Links::Reference,
        glance: true,
        stop: None,
    };
    let written =
        convert_document(RTF, DocumentKind::Rtf, None, &writing).expect("a document that reads");
    assert!(
        written.starts_with("---\nwords: ") && !written.contains("\nurl: "),
        "a glance naming no address in {written:?}"
    );
    assert!(
        written.ends_with("See [the next page][1].\n\n---\n\n[1]: next.html"),
        "the link as written in {written:?}"
    );
}

#[test]
fn a_csv_file_is_a_table() {
    let written = converted(
        b"tea,price\ngreen,4\nblack,5\n",
        DocumentKind::Csv,
        &Writing::default(),
    );
    assert_eq!(
        written,
        "| tea | price |\n| --- | --- |\n| green | 4 |\n| black | 5 |"
    );
}

#[test]
fn a_file_that_is_not_its_kind_does_not_read() {
    let url = Url::parse(AT).expect("an address");
    let error = convert_document(
        b"no zip archive",
        DocumentKind::Docx,
        Some(&url),
        &Writing::default(),
    )
    .expect_err("a file that does not read");
    assert!(
        matches!(error, DocumentError::Unread(_)),
        "unread, not {error:?}"
    );
    assert!(
        std::error::Error::source(&error).is_some(),
        "the reading's own words carried"
    );
}

#[test]
fn a_conversion_told_to_stop_reads_nothing() {
    let url = Url::parse(AT).expect("an address");
    let stop = || true;
    let writing = Writing {
        stop: Some(&stop),
        ..Writing::default()
    };
    let error = convert_document(RTF, DocumentKind::Rtf, Some(&url), &writing)
        .expect_err("a conversion told to stop");
    assert!(
        matches!(error, DocumentError::Stopped),
        "stopped, not {error:?}"
    );
}

#[test]
fn a_kind_is_named_by_its_extension_in_any_case() {
    for kind in DocumentKind::ALL {
        assert_eq!(DocumentKind::of_extension(kind.extension()), Some(kind));
    }
    assert_eq!(DocumentKind::of_extension("DOCX"), Some(DocumentKind::Docx));
    assert_eq!(DocumentKind::of_extension("PDF"), Some(DocumentKind::Pdf));
    assert_eq!(DocumentKind::of_extension("html"), None);
}

/// A PDF of `tests/fixtures/pdf/`.
fn pdf(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/pdf/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).expect("a fixture")
}

/// A text PDF (a heading, a paragraph naming an address, a list, a second heading, a table drawn
/// with its rules) is read from the Markdown `pdf-inspector` writes of it back into the tree, and
/// written by the one writer: its glance, its headings, its link by reference and its table.
#[test]
fn a_pdf_is_written_by_the_one_writer() {
    let url = Url::parse("https://example.com/docs/teas.pdf").expect("an address");
    let writing = Writing {
        links: Links::Reference,
        glance: true,
        stop: None,
    };
    let written = convert_document(&pdf("teas.pdf"), DocumentKind::Pdf, Some(&url), &writing)
        .expect("a PDF that reads");
    assert!(
        written.starts_with("---\nurl: https://example.com/docs/teas.pdf\n"),
        "a glance naming the address in {written:?}"
    );
    assert!(
        written.contains("\nsections:\n  - Green Tea Guide\n  - Prices\nlinks: 1\n\n---\n\n"),
        "a glance naming its sections in {written:?}"
    );
    let body = written.split_once("\n\n---\n\n").map(|(_, body)| body);
    assert_eq!(
        body,
        Some(
            "# Green Tea Guide\n\n\
             Green tea is picked in spring and steamed soon after, so that its leaves stay green. \
             The brewing notes are at [https://example.com/teas/brewing][1].\n\n\
             The teas this guide names are these:\n\n\
             - Sencha, the everyday tea\n- Matcha, ground to a powder\n- Gyokuro, grown in the shade\n\n\
             ## Prices\n\n\
             What each costs, by the pack, is in the table below.\n\n\
             | Tea | Origin | Price |\n| --- | --- | --- |\n| Sencha | Shizuoka | 12 |\n| Matcha | Uji | 30 |\n\n\
             Prices are those of the spring harvest.\n\n---\n\n\
             [1]: https://example.com/teas/brewing"
        ),
        "read back from {written:?}"
    );
}

/// A text PDF whose paragraph follows its list at once, no heading between them: the paragraph is
/// its own, not a lazy continuation of the list's last item (the patched `pdf-inspector` ends the
/// list with a blank line).
#[test]
fn a_paragraph_right_after_a_list_is_its_own() {
    let url = Url::parse("https://example.com/docs/steeping.pdf").expect("an address");
    let written = convert_document(
        &pdf("steeping.pdf"),
        DocumentKind::Pdf,
        Some(&url),
        &Writing::default(),
    )
    .expect("a PDF that reads");
    assert_eq!(
        written,
        "# Steeping Green Tea\n\n\
         Water for green tea is kept below boiling, and the leaves are steeped briefly. \
         The teas steep for these times:\n\n\
         - Sencha, one minute\n- Gyokuro, two minutes\n- Bancha, thirty seconds\n\n\
         A second steeping of the same leaves takes a little less time, and the water may be a \
         little hotter.",
        "read back from {written:?}"
    );
}

/// Items a PDF labels by letters or bracketed numbers, which mark no list in Markdown, are each an
/// item of a list, their labels kept (pdf-inspector's patch), not one paragraph.
#[test]
fn items_labelled_by_letters_or_brackets_are_a_list() {
    let url = Url::parse("https://example.com/docs/labelled.pdf").expect("an address");
    let written = convert_document(
        &pdf("labelled.pdf"),
        DocumentKind::Pdf,
        Some(&url),
        &Writing::default(),
    )
    .expect("a PDF that reads");
    assert_eq!(
        written,
        "# Brewing Rules\n\n\
         Each tea is brewed by these rules:\n\n\
         - a) Sencha at seventy degrees\n- b) Gyokuro at sixty degrees\n\
         - c) Bancha at ninety degrees\n\n\
         ## Serving\n\n\
         A cup is served in three steps:\n\n\
         - (1) Warm the cup\n- (2) Pour the tea\n- (3) Serve it at once",
        "read back from {written:?}"
    );
}

/// No page is read by OCR: a PDF whose only page is an image does not read, saying so.
#[test]
fn a_pdf_with_no_text_does_not_read() {
    let url = Url::parse("https://example.com/docs/scanned.pdf").expect("an address");
    let error = convert_document(
        &pdf("scanned.pdf"),
        DocumentKind::Pdf,
        Some(&url),
        &Writing::default(),
    )
    .expect_err("a PDF with no text");
    assert!(
        matches!(error, DocumentError::Unread(_)),
        "unread, not {error:?}"
    );
    let why = std::error::Error::source(&error).map(ToString::to_string);
    assert_eq!(why.as_deref(), Some("page 1 of 1 needs OCR"));
}
