//! `POST /v1/parse`'s form read into its one type ([`nr_shared::api::ParseForm`]), strictly: a
//! part it does not take, a part given twice but `formats`, or no file is refused.

use axum::extract::Multipart;
use axum::extract::multipart::{MultipartError, MultipartRejection};
use axum::http::StatusCode;
use nr_shared::api::{
    FILE_PART, FORMATS_PART, ParseForm, SYNC_PART, TIMEOUT_MS_PART, UploadedFile,
};
use nr_shared::http::ApiError;
use nr_shared::model::Format;

/// Reads `form` (a body that is no form: 415).
///
/// # Errors
/// [`ApiError`]: 415 for a body that is no `multipart/form-data`; 413 past the body's limit; 400
/// `invalid_body` for a form that does not read, a part it does not take, a part given twice (but
/// `formats`), a value that does not read or no file.
pub(crate) async fn read(
    form: Result<Multipart, MultipartRejection>,
) -> Result<ParseForm, ApiError> {
    let mut form = form.map_err(|rejection| {
        ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            format!(
                "the body is no multipart/form-data form: {}",
                rejection.body_text()
            ),
        )
    })?;
    let mut file = None;
    let mut formats = Vec::new();
    let mut sync = None;
    let mut timeout_ms = None;
    while let Some(field) = form.next_field().await.map_err(not_read)? {
        let name = field.name().unwrap_or_default().to_owned();
        match name.as_str() {
            FILE_PART => {
                once(file.is_some(), FILE_PART)?;
                let content_type = field.content_type().map(str::to_owned);
                let file_name = field.file_name().map(str::to_owned);
                let bytes = field.bytes().await.map_err(not_read)?;
                file = Some(UploadedFile {
                    bytes,
                    content_type,
                    name: file_name,
                });
            }
            FORMATS_PART => {
                let value = field.text().await.map_err(not_read)?;
                let format = Format::parse(value.trim())
                    .map_err(|why| invalid(format!("{FORMATS_PART}: {why}")))?;
                formats.push(format);
            }
            SYNC_PART => {
                once(sync.is_some(), SYNC_PART)?;
                let value = field.text().await.map_err(not_read)?;
                sync = Some(match value.trim() {
                    "true" => true,
                    "false" => false,
                    other => {
                        return Err(invalid(format!(
                            "{SYNC_PART} is true or false, not {other:?}"
                        )));
                    }
                });
            }
            TIMEOUT_MS_PART => {
                once(timeout_ms.is_some(), TIMEOUT_MS_PART)?;
                let value = field.text().await.map_err(not_read)?;
                let ms = value.trim().parse::<u64>().map_err(|_| {
                    invalid(format!(
                        "{TIMEOUT_MS_PART} is a whole number of milliseconds, not {value:?}"
                    ))
                })?;
                timeout_ms = Some(ms);
            }
            other => {
                return Err(invalid(format!(
                    "the form has a part {other:?} it does not take: it takes {FILE_PART}, \
                     {FORMATS_PART}, {SYNC_PART} and {TIMEOUT_MS_PART}"
                )));
            }
        }
    }
    let file = file.ok_or_else(|| invalid(format!("the form has no {FILE_PART} part")))?;
    Ok(ParseForm {
        file,
        formats,
        sync: sync.unwrap_or(true),
        timeout_ms,
    })
}

/// A part `given` before refuses another of its name.
fn once(given: bool, part: &str) -> Result<(), ApiError> {
    if given {
        return Err(invalid(format!("the form has more than one {part} part")));
    }
    Ok(())
}

fn invalid(message: String) -> ApiError {
    ApiError::bad_request("invalid_body", message)
}

/// The form did not read: past its limit (413), else not a well-formed form (400).
fn not_read(err: MultipartError) -> ApiError {
    let status = err.status();
    if status == StatusCode::PAYLOAD_TOO_LARGE {
        return ApiError::new(status, "body_too_large", err.body_text());
    }
    invalid(format!("the form does not read: {}", err.body_text()))
}

#[cfg(test)]
#[path = "../../../tests/unit/services/requests/form.rs"]
mod tests;
