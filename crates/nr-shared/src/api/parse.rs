//! The form of `POST /v1/parse`: a file uploaded to be parsed, and what to make of it, and the
//! check of what needs nothing but the form ([`ParseForm::check`]).

use bytes::Bytes;

use crate::model::Format;

/// The form's part that holds the file, its own `Content-Type` and file name telling what it is.
pub const FILE_PART: &str = "file";
/// The form's part that names a format to make of the file, one part a format.
pub const FORMATS_PART: &str = "formats";
/// The form's part that says whether to wait for the task: `true` or `false`.
pub const SYNC_PART: &str = "sync";
/// The form's part that names the task's time, in milliseconds.
pub const TIMEOUT_MS_PART: &str = "timeout_ms";

/// The file a form uploaded, as its part gave it.
#[derive(Debug, Clone)]
pub struct UploadedFile {
    /// Its bytes.
    pub bytes: Bytes,
    /// The `Content-Type` its part named.
    pub content_type: Option<String>,
    /// The file name its part named.
    pub name: Option<String>,
}

/// `POST /v1/parse`'s form (`multipart/form-data`): its file and what to make of it, one field a
/// part of the same name. The one type of the form: the planner reads the form into it, and the
/// documents show it. A multipart form's schema is one flat object, so nothing in it is flattened.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
pub struct ParseForm {
    /// The file to parse, at most 64 MiB with the rest of the form. What it is (its kind, as a
    /// scrape's reply's) is told by the part's own `Content-Type` when that names a type that is
    /// not generic, else by its file name's extension, else by its bytes. Its `Content-Type`'s
    /// `charset` is the one its text is read by.
    #[cfg_attr(feature = "openapi", schema(value_type = String, format = Binary))]
    pub file: UploadedFile,
    /// A format to make of the file, one `formats` part a format (`-F formats=<a format> -F
    /// formats=<another>`): those a running parser makes of a file of its kind. None: the
    /// deployment's default formats.
    #[cfg_attr(feature = "openapi", serde(default))]
    #[cfg_attr(feature = "openapi", schema(value_type = Vec<String>))]
    pub formats: Vec<Format>,
    /// Wait for the task and answer with its storage keys: `true` or `false`, true when left out.
    #[cfg_attr(feature = "openapi", serde(default))]
    #[cfg_attr(feature = "openapi", schema(default = true))]
    pub sync: bool,
    /// The task's time, in milliseconds from when it is made, from 1 to 3,600,000: its deadline.
    /// Not given: the deployment's time for a parse.
    #[cfg_attr(feature = "openapi", schema(example = 60_000))]
    pub timeout_ms: Option<u64>,
}

#[cfg(feature = "server")]
impl ParseForm {
    /// Its time within its bounds.
    ///
    /// # Errors
    /// [`super::Refused`]: `timeout_ms` out of its bounds.
    pub fn check(&self) -> Result<(), super::Refused> {
        super::refused::timeout(self.timeout_ms)
    }
}
