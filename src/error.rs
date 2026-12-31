//! Error types returned by [`crate::Client`] and parsing/building operations.

use std::time::Duration;

pub use reqwest::StatusCode;

/// Errors returned by Postmark client operations and request builders.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// An underlying HTTP transport error from `reqwest`.
    #[error("HTTP request failed: {0}")]
    Reqwest(#[from] reqwest::Error),

    /// JSON serialization or deserialization failure.
    #[error("JSON serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    /// Filesystem or other I/O failure.
    #[error("IO operation failed: {0}")]
    Io(#[from] std::io::Error),

    /// Invalid client or email request configuration.
    #[error("Configuration error: {0}")]
    Configuration(String),

    /// Non-success HTTP response from the Postmark API (excluding `401 Unauthorized`).
    #[error("Server response error: {status_code} - {message}")]
    ServerResponse {
        status_code: StatusCode,
        message: String,
    },

    /// The Postmark API rejected the server token (`401 Unauthorized`).
    #[error("Authentication failed: {0}")]
    Authentication(String),

    /// An email attachment failed validation or construction.
    #[error("Invalid email attachment: {0}")]
    InvalidAttachment(String),

    /// An HTTP request or response body read exceeded the configured timeout.
    #[error("Operation timed out after {0:?}")]
    Timeout(Duration),
}

/// Error returned when parsing an invalid [`crate::Email`] address.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ParseError(String);

impl ParseError {
    /// Returns the human-readable validation error message.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<watfoe_primitives::EmailError> for ParseError {
    fn from(err: watfoe_primitives::EmailError) -> Self {
        Self(err.to_string())
    }
}
