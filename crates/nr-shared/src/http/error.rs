//! The one error type for the services' HTTP APIs, public and internal.

use axum::Json;
use axum::extract::rejection::{JsonRejection, QueryRejection};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};

use crate::api::{ErrorBody, ErrorDetail};
use crate::error::chain;
use crate::model::TaskId;
use crate::stores::BusError;

/// A failed request, answered in the API's error shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    /// The HTTP status it is answered with.
    pub status: StatusCode,
    /// The stable machine-readable code clients branch on.
    pub code: &'static str,
    /// What is shown to the caller.
    pub message: String,
    /// The task the error is about, when one exists.
    pub task_id: Option<TaskId>,
}

impl ApiError {
    /// An error of `status` with `code` and `message`.
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            task_id: None,
        }
    }

    /// The error is about task `id`, which exists.
    #[must_use]
    pub fn for_task(self, id: TaskId) -> Self {
        Self {
            task_id: Some(id),
            ..self
        }
    }

    /// 400 with `code`.
    pub fn bad_request(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, code, message)
    }

    /// 404, `not_found`.
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", message)
    }

    /// 503 with `code`.
    pub fn unavailable(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, code, message)
    }

    /// 500, `internal`.
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", message)
    }

    /// A dependency (Valkey, Postgres, the object stores) failed.
    pub fn dependency(what: &'static str, err: &(dyn std::error::Error + 'static)) -> Self {
        tracing::error!(dependency = what, error = %chain(err), "dependency failed");
        Self::unavailable(
            "dependency_unavailable",
            format!("{what} is unavailable, retry later"),
        )
    }

    /// A route's own failure: answered 500 with `err`'s own message, and logged as an error with
    /// its causes.
    pub fn failed(err: &(dyn std::error::Error + 'static)) -> Self {
        tracing::error!(error = %chain(err), "request failed");
        Self::internal(err.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = ErrorBody {
            error: ErrorDetail {
                code: self.code.to_string(),
                message: self.message,
                task_id: self.task_id,
            },
        };
        (self.status, Json(body)).into_response()
    }
}

impl From<BusError> for ApiError {
    fn from(err: BusError) -> Self {
        Self::dependency("valkey", &err)
    }
}

#[cfg(feature = "postgres")]
impl From<crate::records::Error> for ApiError {
    fn from(err: crate::records::Error) -> Self {
        Self::dependency("postgres", &err)
    }
}

#[cfg(feature = "postgres")]
impl From<crate::records::state::Error> for ApiError {
    fn from(err: crate::records::state::Error) -> Self {
        use crate::records::state::Error;
        match err {
            Error::Store(err) => err.into(),
            Error::Records(err) => err.into(),
        }
    }
}

/// Bodies that are not JSON, too large or not `application/json` keep axum's status (400/413/415)
/// and get our error shape.
impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        let text = rejection.body_text();
        let status = match &rejection {
            JsonRejection::JsonDataError(_) => StatusCode::BAD_REQUEST,
            _ => rejection.status(),
        };
        let code = match status {
            StatusCode::PAYLOAD_TOO_LARGE => "body_too_large",
            StatusCode::UNSUPPORTED_MEDIA_TYPE => "unsupported_media_type",
            _ => "invalid_body",
        };
        Self::new(status, code, text)
    }
}

/// A query that does not fit its parameters (one of the wrong type, or one they do not have): 400.
impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::bad_request("invalid_query", rejection.body_text())
    }
}

#[cfg(test)]
#[path = "../../tests/unit/http/error.rs"]
mod tests;
