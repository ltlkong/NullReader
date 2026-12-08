//! What a file is: one table of content kinds, by which every scraper tells what a step's reply is
//! and the planner what an uploaded file is.

mod adapt;

use std::borrow::Cow;

use http::HeaderMap;
use http::header::CONTENT_TYPE;
use mime::Mime;

use crate::model::{ContentKind, EngineClass, FormatSpec};

/// The file every step stores its reply as, whatever its kind: the user asks for it as `content`.
pub const CONTENT: FormatSpec =
    FormatSpec::new("content", "bin", "application/octet-stream", false);

/// The type a page a tool serialised is stored with: its HTML, in UTF-8.
pub const SERIALISED_PAGE: &str = "text/html; charset=utf-8";

/// The type a style sheet a page links to is stored with, its bytes as they came.
pub const STYLE_SHEET: &str = "text/css";

/// How many of a reply's first bytes tell what it is when its type does not.
pub const SNIFFED_BYTES: usize = 8192;

/// Media types that say only "bytes": a reply of one is told by its bytes, as one with no type is.
const GENERIC: &[&str] = &["application/octet-stream", "binary/octet-stream"];

/// What a reply that names no type is when its bytes are text and of no format.
const TEXT_UNNAMED: &str = "text/html";

/// What a reply that names no type stays when its bytes are binary of no format the table names.
const BINARY_UNNAMED: &str = "application/octet-stream";

/// The kinds of file a step's reply is stored as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A page's HTML.
    Html,
    /// A PDF document.
    Pdf,
    /// A Word document.
    Docx,
    /// A Word 97-2003 document.
    Doc,
    /// An Excel workbook.
    Xlsx,
    /// An Excel 97-2003 workbook.
    Xls,
    /// A binary Excel workbook.
    Xlsb,
    /// A `PowerPoint` presentation.
    Pptx,
    /// A `PowerPoint` 97-2003 presentation.
    Ppt,
    /// An `OpenDocument` text.
    Odt,
    /// An `OpenDocument` spreadsheet.
    Ods,
    /// An `OpenDocument` presentation.
    Odp,
    /// Rich text.
    Rtf,
    /// An EPUB book.
    Epub,
    /// Comma-separated values.
    Csv,
    /// Plain text.
    Text,
    /// A Markdown file (`text/markdown`), named `md`.
    Md,
    /// JSON (with its structured syntax suffixes: `application/ld+json`).
    Json,
    /// XML (with its structured syntax suffixes: `application/rss+xml`).
    Xml,
    /// An image of any format.
    Image,
    /// A type none of the others names, kept as it came.
    Other,
}

/// What a browser makes of a reply of a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// A page, driven until it is ready and read.
    Page,
    /// A document it shows with its own bytes.
    Sent,
    /// No page: one it shows in a viewer of its own (a PDF) or downloads.
    NotAPage,
}

/// What the table says of a kind.
struct Facts {
    /// Its name, as producers declare it.
    name: &'static str,
    /// The extension of its stored files.
    extension: &'static str,
    /// The media types that name it exactly; a family of them is [`FAMILIES`]'.
    media_types: &'static [&'static str],
    /// Whether its files are text.
    text: bool,
}

impl Kind {
    /// Every kind, in the table's order.
    pub const ALL: [Kind; 21] = [
        Kind::Html,
        Kind::Pdf,
        Kind::Docx,
        Kind::Doc,
        Kind::Xlsx,
        Kind::Xls,
        Kind::Xlsb,
        Kind::Pptx,
        Kind::Ppt,
        Kind::Odt,
        Kind::Ods,
        Kind::Odp,
        Kind::Rtf,
        Kind::Epub,
        Kind::Csv,
        Kind::Text,
        Kind::Md,
        Kind::Json,
        Kind::Xml,
        Kind::Image,
        Kind::Other,
    ];

    /// The table (see the module).
    const fn facts(self) -> Facts {
        const fn of(
            name: &'static str,
            extension: &'static str,
            media_types: &'static [&'static str],
            text: bool,
        ) -> Facts {
            Facts {
                name,
                extension,
                media_types,
                text,
            }
        }
        match self {
            Kind::Html => of(
                "html",
                "html",
                &["text/html", "application/xhtml+xml"],
                true,
            ),
            Kind::Pdf => of("pdf", "pdf", &["application/pdf"], false),
            Kind::Docx => of(
                "docx",
                "docx",
                &["application/vnd.openxmlformats-officedocument.wordprocessingml.document"],
                false,
            ),
            Kind::Doc => of("doc", "doc", &["application/msword"], false),
            Kind::Xlsx => of(
                "xlsx",
                "xlsx",
                &["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"],
                false,
            ),
            Kind::Xls => of("xls", "xls", &["application/vnd.ms-excel"], false),
            // Media types are compared lowercased, as `mime` reads them.
            Kind::Xlsb => of(
                "xlsb",
                "xlsb",
                &["application/vnd.ms-excel.sheet.binary.macroenabled.12"],
                false,
            ),
            Kind::Pptx => of(
                "pptx",
                "pptx",
                &["application/vnd.openxmlformats-officedocument.presentationml.presentation"],
                false,
            ),
            Kind::Ppt => of("ppt", "ppt", &["application/vnd.ms-powerpoint"], false),
            Kind::Odt => of(
                "odt",
                "odt",
                &["application/vnd.oasis.opendocument.text"],
                false,
            ),
            Kind::Ods => of(
                "ods",
                "ods",
                &["application/vnd.oasis.opendocument.spreadsheet"],
                false,
            ),
            Kind::Odp => of(
                "odp",
                "odp",
                &["application/vnd.oasis.opendocument.presentation"],
                false,
            ),
            Kind::Rtf => of("rtf", "rtf", &["application/rtf", "text/rtf"], true),
            Kind::Epub => of("epub", "epub", &["application/epub+zip"], false),
            Kind::Csv => of("csv", "csv", &["text/csv"], true),
            Kind::Text => of("text", "txt", &["text/plain"], true),
            Kind::Md => of("md", "md", &["text/markdown"], true),
            Kind::Json => of("json", "json", &["application/json"], true),
            Kind::Xml => of("xml", "xml", &["application/xml", "text/xml"], true),
            // Its files' extension is the image's own (`IMAGE_EXTENSIONS`).
            Kind::Image => of("image", "bin", &[], false),
            Kind::Other => of("other", "bin", &[], false),
        }
    }

    /// Its name, as producers declare it.
    pub const fn name(self) -> &'static str {
        self.facts().name
    }

    /// As the open name producers declare.
    pub const fn declared(self) -> ContentKind {
        ContentKind::from_static(self.name())
    }

    /// The extension of its stored files (an image's is its format's, [`Content::spec`]).
    pub const fn extension(self) -> &'static str {
        self.facts().extension
    }

    /// Whether its files are text.
    pub const fn is_text(self) -> bool {
        self.facts().text
    }

    /// What a browser makes of this kind.
    pub const fn shown(self) -> Shown {
        match self {
            Kind::Html => Shown::Page,
            Kind::Json | Kind::Xml | Kind::Text | Kind::Image => Shown::Sent,
            _ => Shown::NotAPage,
        }
    }

    /// The kind whose files' extension is `extension` (any case) and the media type its files are
    /// stored with; none for an extension no kind names, nor for the `bin` of the kinds that name
    /// no extension of their own.
    fn of_extension(extension: &str) -> Option<(Kind, &'static str)> {
        let extension = extension.to_ascii_lowercase();
        let image = IMAGE_EXTENSIONS
            .iter()
            .find(|(_, named)| *named == extension)
            .map(|(media, _)| (Kind::Image, *media));
        image.or_else(|| {
            Kind::ALL.into_iter().find_map(|kind| {
                let facts = kind.facts();
                (facts.extension == extension && facts.extension != "bin")
                    .then(|| facts.media_types.first().map(|media| (kind, *media)))
                    .flatten()
            })
        })
    }

    /// The kind a media type names.
    fn of_media_type(media: &str) -> Kind {
        Kind::ALL
            .into_iter()
            .find(|kind| kind.facts().media_types.contains(&media))
            .or_else(|| {
                FAMILIES
                    .iter()
                    .find(|(holds, _)| holds(media))
                    .map(|(_, kind)| *kind)
            })
            .unwrap_or(Kind::Other)
    }
}

/// A family of media types: whether a media type is of it, and its kind.
type Family = (fn(&str) -> bool, Kind);

/// Kinds named by a family of media types, tried in order.
const FAMILIES: &[Family] = &[
    (|media| media.starts_with("image/"), Kind::Image),
    (|media| suffixed(media, "json"), Kind::Json),
    (|media| suffixed(media, "xml"), Kind::Xml),
];

/// An image's file extension by its media type.
const IMAGE_EXTENSIONS: &[(&str, &str)] = &[
    ("image/png", "png"),
    ("image/apng", "apng"),
    ("image/jpeg", "jpg"),
    ("image/jpg", "jpg"),
    ("image/pjpeg", "jpg"),
    ("image/gif", "gif"),
    ("image/webp", "webp"),
    ("image/svg+xml", "svg"),
    ("image/avif", "avif"),
    ("image/x-icon", "ico"),
    ("image/vnd.microsoft.icon", "ico"),
    ("image/bmp", "bmp"),
    ("image/x-ms-bmp", "bmp"),
    ("image/tiff", "tiff"),
    ("image/heic", "heic"),
    ("image/heif", "heif"),
    ("image/jxl", "jxl"),
    ("image/jp2", "jp2"),
];

/// Whether `media`'s subtype is `suffix` or ends in `+suffix`.
fn suffixed(media: &str, suffix: &str) -> bool {
    media.split_once('/').is_some_and(|(_, sub)| {
        sub == suffix
            || sub
                .strip_suffix(suffix)
                .is_some_and(|rest| rest.ends_with('+'))
    })
}

/// The kinds a scraper of `class` may output.
pub fn kinds(class: EngineClass) -> Vec<ContentKind> {
    Kind::ALL
        .into_iter()
        .filter(|kind| class != EngineClass::Heavy || kind.shown() != Shown::NotAPage)
        .map(Kind::declared)
        .collect()
}

/// A step's reply as what it is: its kind and the type it is stored with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Content {
    /// Its kind.
    pub kind: Kind,
    /// The type it is stored with.
    pub content_type: String,
}

impl Content {
    /// A page a tool serialised (a browser's or a renderer's HTML): `html`, in UTF-8.
    pub fn serialised_page() -> Self {
        Self {
            kind: Kind::Html,
            content_type: SERIALISED_PAGE.to_string(),
        }
    }

    /// What a reply that named `header` as its `Content-Type`, its body beginning with `first`, is
    /// (see the module).
    pub fn of(header: Option<&str>, first: &[u8]) -> Self {
        if let Some(content) = Self::named(header) {
            return content;
        }
        let shown = match adapt::sniffed(first) {
            adapt::Sniffed::Format(media) => media,
            adapt::Sniffed::Text => TEXT_UNNAMED,
            adapt::Sniffed::Binary => BINARY_UNNAMED,
        };
        Self {
            kind: Kind::of_media_type(shown),
            content_type: shown.to_string(),
        }
    }

    /// What an uploaded file is: by the type its part named (`header`) when that tells it, else by
    /// the extension of its file name (`name`) when a kind's files have it, else by its first bytes
    /// (`first`), as [`Content::of`] tells a reply.
    pub fn of_upload(header: Option<&str>, name: Option<&str>, first: &[u8]) -> Self {
        if let Some(content) = Self::named(header) {
            return content;
        }
        let by_name = name
            .and_then(|name| name.rsplit_once('.'))
            .and_then(|(_, extension)| Kind::of_extension(extension));
        if let Some((kind, media)) = by_name {
            return Self {
                kind,
                content_type: media.to_string(),
            };
        }
        Self::of(None, first)
    }

    /// What a reply is by its `Content-Type` alone, when that tells it.
    pub fn named(header: Option<&str>) -> Option<Self> {
        let header = header?;
        let media = media_type(header)?;
        if GENERIC.contains(&media.as_str()) {
            return None;
        }
        Some(Self {
            kind: Kind::of_media_type(&media),
            content_type: header.to_string(),
        })
    }

    /// What a reply is by its headers alone, its body unread.
    pub fn of_headers(headers: &HeaderMap) -> Self {
        Self::of(content_type(headers), &[])
    }

    /// The `content` file's declaration for this reply.
    pub fn spec(&self) -> FormatSpec {
        FormatSpec {
            format: CONTENT.format,
            extension: Cow::Borrowed(self.extension()),
            content_type: Cow::Owned(self.content_type.clone()),
            text: self.kind.is_text(),
            looks: false,
        }
    }

    /// The extension of its stored file.
    fn extension(&self) -> &'static str {
        if self.kind != Kind::Image {
            return self.kind.extension();
        }
        media_type(&self.content_type)
            .and_then(|media| {
                IMAGE_EXTENSIONS
                    .iter()
                    .find(|(named, _)| *named == media)
                    .map(|(_, extension)| *extension)
            })
            .unwrap_or(self.kind.extension())
    }

    /// The reply in words: `the reply came as pdf (application/pdf)`.
    pub fn described(&self) -> String {
        format!(
            "the reply came as {} ({})",
            self.kind.name(),
            self.content_type
        )
    }
}

/// The `Content-Type` a reply named, when it reads as text.
pub fn content_type(headers: &HeaderMap) -> Option<&str> {
    headers.get(CONTENT_TYPE).and_then(|v| v.to_str().ok())
}

/// The charset a reply's `Content-Type` names.
pub fn charset(headers: &HeaderMap) -> Option<String> {
    charset_named(content_type(headers)?)
}

/// The charset a `Content-Type` value names.
pub fn charset_named(content_type: &str) -> Option<String> {
    html_encoding::charset_named(content_type)
}

/// What a `Content-Type` value names, read by [`mime`].
pub fn mime_of(value: &str) -> Option<Mime> {
    let mime = value.parse::<Mime>().ok()?;
    // `mime` reads `text/` as a type with an empty subtype.
    (!mime.subtype().as_str().is_empty()).then_some(mime)
}

/// Whether a `Content-Type` value names text: any `text/` type, JSON or a `+json` type.
pub fn is_text(value: &str) -> bool {
    mime_of(value).is_some_and(|mime| {
        mime.type_() == mime::TEXT
            || mime.subtype() == mime::JSON
            || mime.suffix() == Some(mime::JSON)
    })
}

/// The media type a `Content-Type` names, lowercased and without its parameters, whatever they are.
fn media_type(value: &str) -> Option<String> {
    let essence = value.split(';').next()?.trim();
    mime_of(essence).map(|mime| mime.essence_str().to_owned())
}

#[cfg(test)]
#[path = "../../tests/unit/content/mod.rs"]
mod tests;
