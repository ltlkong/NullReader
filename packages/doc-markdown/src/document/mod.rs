//! A document's file: read into `anydoc`'s model, which is turned into the tree the one writer
//! writes ([`build`]); a PDF, which has no form in that model, read from the Markdown `anydoc` has
//! `pdf-inspector` write of it back into the tree ([`pdf`]).

mod build;
mod pdf;

#[cfg(test)]
#[path = "../../tests/unit/document/mod.rs"]
mod tests;

use std::fmt;

use anydoc::{ConvertError, Format};
use url::Url;

use crate::caller::{Stop, Stopped};
use crate::{Writing, write};

/// The kinds of document file this package reads, each named by its file extension.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum DocumentKind {
    /// A PDF document.
    Pdf,
    /// A Word 97-2003 document.
    Doc,
    /// A Word document.
    Docx,
    /// An `OpenDocument` text.
    Odt,
    /// Rich text.
    Rtf,
    /// An EPUB book.
    Epub,
    /// A `PowerPoint` 97-2003 presentation.
    Ppt,
    /// A `PowerPoint` presentation.
    Pptx,
    /// An `OpenDocument` presentation.
    Odp,
    /// An Excel 97-2003 workbook.
    Xls,
    /// An Excel workbook.
    Xlsx,
    /// A binary Excel workbook.
    Xlsb,
    /// An `OpenDocument` spreadsheet.
    Ods,
    /// Comma-separated values.
    Csv,
}

impl DocumentKind {
    /// Every kind, in the order above.
    pub const ALL: [DocumentKind; 14] = [
        DocumentKind::Pdf,
        DocumentKind::Doc,
        DocumentKind::Docx,
        DocumentKind::Odt,
        DocumentKind::Rtf,
        DocumentKind::Epub,
        DocumentKind::Ppt,
        DocumentKind::Pptx,
        DocumentKind::Odp,
        DocumentKind::Xls,
        DocumentKind::Xlsx,
        DocumentKind::Xlsb,
        DocumentKind::Ods,
        DocumentKind::Csv,
    ];

    /// The extension that names it, lowercase.
    pub const fn extension(self) -> &'static str {
        match self {
            DocumentKind::Pdf => "pdf",
            DocumentKind::Doc => "doc",
            DocumentKind::Docx => "docx",
            DocumentKind::Odt => "odt",
            DocumentKind::Rtf => "rtf",
            DocumentKind::Epub => "epub",
            DocumentKind::Ppt => "ppt",
            DocumentKind::Pptx => "pptx",
            DocumentKind::Odp => "odp",
            DocumentKind::Xls => "xls",
            DocumentKind::Xlsx => "xlsx",
            DocumentKind::Xlsb => "xlsb",
            DocumentKind::Ods => "ods",
            DocumentKind::Csv => "csv",
        }
    }

    /// The kind a file extension names, in any case; none for one this package reads no document
    /// of.
    pub fn of_extension(extension: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.extension().eq_ignore_ascii_case(extension))
    }

    /// The format `anydoc` reads it as.
    fn format(self) -> Format {
        match self {
            DocumentKind::Pdf => Format::Pdf,
            DocumentKind::Doc => Format::Doc,
            DocumentKind::Docx => Format::Docx,
            DocumentKind::Odt => Format::Odt,
            DocumentKind::Rtf => Format::Rtf,
            DocumentKind::Epub => Format::Epub,
            DocumentKind::Ppt => Format::Ppt,
            DocumentKind::Pptx => Format::Pptx,
            DocumentKind::Odp => Format::Odp,
            DocumentKind::Xls | DocumentKind::Xlsx | DocumentKind::Xlsb => Format::Excel,
            DocumentKind::Ods => Format::Ods,
            DocumentKind::Csv => Format::Csv,
        }
    }
}

/// Why a document's file made no Markdown.
#[derive(Debug)]
pub enum DocumentError {
    /// Told to stop ([`Writing::stop`]), before or after the file was read, or as it was written.
    Stopped,
    /// The file crosses one of its reading's fixed limits (what it inflates to, how deep it nests,
    /// how many nodes it holds): read whole, it would take more than a document may.
    TooLarge(Unread),
    /// The file does not read as its kind: malformed, encrypted, or missing a part it needs; or a
    /// PDF with a page only OCR would read, or with no text at all.
    Unread(Unread),
}

impl fmt::Display for DocumentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DocumentError::Stopped => "the conversion was told to stop",
            DocumentError::TooLarge(_) => "the document is past a limit of its reading",
            DocumentError::Unread(_) => "the document does not read",
        })
    }
}

impl std::error::Error for DocumentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            DocumentError::Stopped => None,
            DocumentError::TooLarge(why) | DocumentError::Unread(why) => Some(why),
        }
    }
}

impl From<Stopped> for DocumentError {
    fn from(_: Stopped) -> Self {
        DocumentError::Stopped
    }
}

impl From<ConvertError> for DocumentError {
    fn from(error: ConvertError) -> Self {
        match error {
            ConvertError::ResourceLimit { .. } => DocumentError::TooLarge(Unread(error)),
            error => DocumentError::Unread(Unread(error)),
        }
    }
}

/// What the reading of a document's file said of it, as it says it.
#[derive(Debug)]
pub struct Unread(ConvertError);

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for Unread {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        std::error::Error::source(&self.0)
    }
}

/// The Markdown of a document's file of the kind `kind` at `url` (what its relative links are
/// resolved against, and what its glance names; none for a file that has no address, whose
/// relative links are written as they stand), as `writing` says: the file read into `anydoc`'s
/// model and that turned into the tree the one writer writes; a PDF, which has no form in that
/// model, read to the Markdown `anydoc` has `pdf-inspector` write of it, and that read back into the
/// tree. No page is read by OCR: a PDF with a scanned or image-only page does not read, saying so.
/// Its reading cannot be told to stop: it is asked before the file is read and after, and as the
/// Markdown is read back and written.
///
/// # Errors
/// [`DocumentError::Stopped`] when `writing` stopped it; [`DocumentError::TooLarge`] and
/// [`DocumentError::Unread`] when the file does not read, saying why.
///
/// # Examples
///
/// ```
/// use doc_markdown::{DocumentKind, Writing, convert_document};
/// use url::Url;
///
/// let url = Url::parse("https://example.com/prices.csv").unwrap();
/// let csv = b"tea,price\ngreen,4\nblack,5\n";
/// let markdown = convert_document(csv, DocumentKind::Csv, Some(&url), &Writing::default())?;
/// assert_eq!(markdown, "| tea | price |\n| --- | --- |\n| green | 4 |\n| black | 5 |");
/// # Ok::<(), doc_markdown::DocumentError>(())
/// ```
pub fn convert_document(
    bytes: &[u8],
    kind: DocumentKind,
    url: Option<&Url>,
    writing: &Writing<'_>,
) -> Result<String, DocumentError> {
    let stop = Stop::new(writing.stop);
    stop.now()?;
    if kind == DocumentKind::Pdf {
        let markdown = anydoc::to_markdown_bytes(bytes, kind.format())?;
        stop.now()?;
        let tree = pdf::tree(&markdown, url, &stop)?;
        return Ok(write::whole(&tree, url, writing, &stop)?);
    }
    let document = anydoc::to_document(bytes, kind.format())?;
    stop.now()?;
    let tree = build::tree(&document, url, &stop)?;
    Ok(write::whole(&tree, url, writing, &stop)?)
}
