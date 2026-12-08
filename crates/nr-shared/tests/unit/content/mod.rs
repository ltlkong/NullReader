use super::*;

use http::HeaderValue;

/// What a reply named `header` and beginning with `first` is.
fn of(header: Option<&str>, first: &[u8]) -> Content {
    Content::of(header, first)
}

#[test]
fn a_type_that_names_a_kind_decides_whatever_the_bytes() {
    let pdf = of(Some("application/pdf"), b"<html><body>a page</body></html>");
    assert_eq!(pdf.kind, Kind::Pdf);
    assert_eq!(
        pdf.content_type, "application/pdf",
        "the type the reply named"
    );
    let page = of(Some("text/html; charset=windows-1252"), b"%PDF-1.7");
    assert_eq!(page.kind, Kind::Html);
    assert_eq!(page.content_type, "text/html; charset=windows-1252");
    assert_eq!(of(Some("Application/JSON"), b"").kind, Kind::Json);
    assert_eq!(of(Some("application/ld+json"), b"").kind, Kind::Json);
    assert_eq!(of(Some("application/rss+xml"), b"").kind, Kind::Xml);
    assert_eq!(of(Some("text/xml"), b"").kind, Kind::Xml);
    assert_eq!(of(Some("text/plain"), b"").kind, Kind::Text);
    assert_eq!(of(Some("text/csv"), b"").kind, Kind::Csv);
    assert_eq!(of(Some("text/markdown"), b"").kind, Kind::Md);
    assert_eq!(Kind::Md.name(), "md");
    assert_eq!(of(Some("application/xhtml+xml"), b"").kind, Kind::Html);
    assert_eq!(
        of(
            Some("application/vnd.openxmlformats-officedocument.wordprocessingml.document"),
            b""
        )
        .kind,
        Kind::Docx
    );
    // A type none names is kept as it came.
    let other = of(Some("application/zip"), b"PK\x03\x04");
    assert_eq!(
        (other.kind, other.content_type.as_str()),
        (Kind::Other, "application/zip")
    );
}

/// The Office 97-2003 files and the binary workbook, each named by its type, are no page.
#[test]
fn the_legacy_office_kinds_are_named_by_their_types() {
    for (header, kind, extension) in [
        ("application/msword", Kind::Doc, "doc"),
        ("application/vnd.ms-excel", Kind::Xls, "xls"),
        (
            "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
            Kind::Xlsb,
            "xlsb",
        ),
        ("application/vnd.ms-powerpoint", Kind::Ppt, "ppt"),
    ] {
        let content = of(Some(header), b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
        assert_eq!(content.kind, kind, "{header}");
        assert_eq!(kind.name(), extension);
        let spec = content.spec();
        assert_eq!(
            (
                spec.extension.as_ref(),
                spec.content_type.as_ref(),
                spec.text
            ),
            (extension, header, false),
            "{header}"
        );
        assert_eq!(kind.shown(), Shown::NotAPage, "{header}");
    }
}

#[test]
fn an_svg_is_an_image_before_it_is_xml() {
    assert_eq!(of(Some("image/svg+xml"), b"<svg/>").kind, Kind::Image);
    assert_eq!(of(Some("image/png"), b"").kind, Kind::Image);
}

#[test]
fn a_gzip_file_sent_as_such_is_other() {
    let gzip = [0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00];
    assert_eq!(of(Some("application/gzip"), &gzip).kind, Kind::Other);
    assert_eq!(of(Some("application/x-gzip"), &gzip).kind, Kind::Other);
    // Told by its bytes alone, it is other too.
    assert_eq!(of(None, &gzip).kind, Kind::Other);
}

#[test]
fn a_generic_type_or_none_is_told_by_the_bytes() {
    let pdf = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj";
    for header in [
        None,
        Some("application/octet-stream"),
        Some("binary/octet-stream"),
        Some("not a type"),
        Some("text/"),
    ] {
        let content = of(header, pdf);
        assert_eq!(content.kind, Kind::Pdf, "{header:?}");
        assert_eq!(
            content.content_type, "application/pdf",
            "the type the bytes showed"
        );
    }
    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    assert_eq!(of(Some("application/octet-stream"), png).kind, Kind::Image);
}

/// Text that names no type is a page, as a browser reads it; binary of no format is other.
#[test]
fn text_without_a_type_is_html_and_binary_is_other() {
    let text = of(None, b"just some words, no markup at all\n");
    assert_eq!(
        (text.kind, text.content_type.as_str()),
        (Kind::Html, "text/html")
    );
    let binary = of(None, &[0x00, 0x01, 0x02, 0xff, 0xfe, 0x00, 0x10, 0x80]);
    assert_eq!(
        (binary.kind, binary.content_type.as_str()),
        (Kind::Other, "application/octet-stream")
    );
}

#[test]
fn each_kind_is_stored_as_content_with_its_extension_and_the_type_it_came_with() {
    let spec = of(Some("application/pdf"), b"").spec();
    assert_eq!(
        (
            spec.format.as_str(),
            spec.extension.as_ref(),
            spec.content_type.as_ref(),
            spec.text
        ),
        ("content", "pdf", "application/pdf", false)
    );
    let other = of(Some("application/zip"), b"").spec();
    assert_eq!(other.extension.as_ref(), "bin");
    let md = of(Some("text/markdown; charset=utf-8"), b"").spec();
    assert_eq!((md.extension.as_ref(), md.text), ("md", true));
    let page = Content::serialised_page().spec();
    assert_eq!(
        (
            page.extension.as_ref(),
            page.content_type.as_ref(),
            page.text
        ),
        ("html", "text/html; charset=utf-8", true)
    );
}

/// An image is stored under its own format's extension, by the type it named or its bytes showed.
#[test]
fn an_image_is_stored_under_its_own_formats_extension() {
    let extension = |header: Option<&str>, first: &[u8]| {
        let spec = of(header, first).spec();
        assert_eq!(spec.content_type.as_ref(), of(header, first).content_type);
        spec.extension.into_owned()
    };
    for (header, expected) in [
        ("image/png", "png"),
        ("image/jpeg", "jpg"),
        ("image/gif", "gif"),
        ("image/webp", "webp"),
        ("Image/SVG+XML; charset=utf-8", "svg"),
        ("image/avif", "avif"),
        ("image/x-icon", "ico"),
        ("image/vnd.microsoft.icon", "ico"),
        ("image/bmp", "bmp"),
        ("image/tiff", "tiff"),
        ("image/x-made-up", "bin"),
    ] {
        assert_eq!(extension(Some(header), b""), expected, "{header}");
    }
    // Told by its bytes.
    assert_eq!(extension(None, b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"), "png");
    assert_eq!(
        extension(Some("application/octet-stream"), b"GIF89a\x01\0\x01\0"),
        "gif"
    );
}

#[test]
fn a_browser_declares_the_kinds_it_shows_and_light_and_http_every_kind() {
    let names = |class| -> Vec<String> {
        kinds(class)
            .iter()
            .map(|kind| kind.as_str().to_string())
            .collect()
    };
    assert_eq!(
        names(EngineClass::Heavy),
        ["html", "text", "json", "xml", "image"]
    );
    assert_eq!(names(EngineClass::Light).len(), Kind::ALL.len());
    assert_eq!(names(EngineClass::Http).len(), Kind::ALL.len());
    assert_eq!(Kind::Pdf.shown(), Shown::NotAPage);
    assert_eq!(Kind::Json.shown(), Shown::Sent);
    assert_eq!(Kind::Html.shown(), Shown::Page);
}

#[test]
fn the_charset_is_the_one_the_content_type_names() {
    let named = |value: &str| {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_str(value).unwrap());
        charset(&headers)
    };
    assert_eq!(
        named("text/html; charset=windows-1252").as_deref(),
        Some("windows-1252")
    );
    assert_eq!(named("text/html"), None);
    assert_eq!(charset(&HeaderMap::new()), None, "no type names none");
}

/// An upload is told by the type its part named, else by its file name's extension, else by its
/// bytes.
#[test]
fn an_upload_is_told_by_its_type_then_its_name_then_its_bytes() {
    let csv = b"name,price\ntea,4\n";
    let by_type = Content::of_upload(Some("text/csv"), Some("prices.json"), csv);
    assert_eq!(
        (by_type.kind, by_type.content_type.as_str()),
        (Kind::Csv, "text/csv")
    );
    // `curl -F file=@prices.csv` names a generic type: the name tells it.
    let by_name = Content::of_upload(Some("application/octet-stream"), Some("prices.CSV"), csv);
    assert_eq!(
        (by_name.kind, by_name.content_type.as_str()),
        (Kind::Csv, "text/csv")
    );
    let json = Content::of_upload(None, Some("item.json"), b"{}");
    assert_eq!(
        (json.kind, json.content_type.as_str()),
        (Kind::Json, "application/json")
    );
    let image = Content::of_upload(None, Some("logo.png"), b"");
    assert_eq!(
        (image.kind, image.content_type.as_str()),
        (Kind::Image, "image/png")
    );
    assert_eq!(
        Content::of_upload(None, Some("notes.txt"), b"").kind,
        Kind::Text
    );
    // A name no kind's files have, or none: the bytes tell it.
    let by_bytes = Content::of_upload(None, Some("report.bin"), b"%PDF-1.7");
    assert_eq!(by_bytes.kind, Kind::Pdf);
    assert_eq!(Content::of_upload(None, None, csv).kind, Kind::Html);
    assert_eq!(
        Content::of_upload(None, Some("noextension"), b"\0\x01\x02").kind,
        Kind::Other
    );
}
