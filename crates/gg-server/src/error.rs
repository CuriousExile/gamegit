//! JSON API errors.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    /// Structured detail for clients (e.g. merge blockers).
    pub details: Option<serde_json::Value>,
}

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        ApiError {
            status,
            code,
            message: message.into(),
            details: None,
        }
    }
    pub fn with_details(mut self, details: serde_json::Value) -> Self {
        self.details = Some(details);
        self
    }
    pub fn bad_request(m: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", m)
    }
    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "authentication required",
        )
    }
    pub fn forbidden(m: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", m)
    }
    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", "not found")
    }
    pub fn conflict(m: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", m)
    }
    pub fn internal(m: impl std::fmt::Display) -> Self {
        tracing::error!("internal error: {m}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "internal server error",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut error = json!({ "code": self.code, "message": self.message });
        if let Some(d) = self.details {
            error["details"] = d;
        }
        (self.status, Json(json!({ "error": error }))).into_response()
    }
}

impl From<gg_store::StoreError> for ApiError {
    fn from(e: gg_store::StoreError) -> Self {
        match e {
            gg_store::StoreError::Conflict(c) => {
                ApiError::conflict(format!("already exists ({c})"))
            }
            gg_store::StoreError::Invalid(m) => ApiError::bad_request(m),
            gg_store::StoreError::InsufficientFunds { .. } => ApiError::new(
                StatusCode::CONFLICT,
                "insufficient_gold",
                "not enough gold",
            ),
            other => ApiError::internal(other),
        }
    }
}

impl From<gg_backend::GitError> for ApiError {
    fn from(e: gg_backend::GitError) -> Self {
        match e {
            gg_backend::GitError::NotFound => ApiError::not_found(),
            other => ApiError::internal(other),
        }
    }
}
