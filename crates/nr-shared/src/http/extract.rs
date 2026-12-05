//! Extractors whose rejections use the API error shape instead of axum's plain-text defaults.

use axum::extract::{FromRequest, FromRequestParts};

use super::ApiError;

/// [`axum::Json`] with [`ApiError`] rejections.
#[derive(Debug, FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
pub struct ApiJson<T>(pub T);

/// [`axum::extract::Query`] with [`ApiError`] rejections.
#[derive(Debug, FromRequestParts)]
#[from_request(via(axum::extract::Query), rejection(ApiError))]
pub struct ApiQuery<T>(pub T);
