//! Lightweight asynchronous Rust client for sending individual and batch emails
//! via the [Postmark](https://postmarkapp.com/developer) Email API.
//!
//! # Example
//!
//! ```no_run
//! use postmark_client::{Client, Email, OutboundEmailBody, SecretString};
//!
//! # async fn run() -> Result<(), Box<dyn std::error::Error>> {
//! let client = Client::builder()
//!     .sender(Email::parse("sender@example.com")?)
//!     .auth_token(SecretString::from("your-postmark-token"))
//!     .build()?;
//!
//! let email = OutboundEmailBody::builder(Email::parse("recipient@example.com")?)
//!     .subject("Hello from Rust!")
//!     .text_body("Hello! This is plain text content.")
//!     .build()?;
//!
//! let response = client.send(&email).await?;
//! println!("Sent message: {:?}", response.message_id());
//! # Ok(())
//! # }
//! ```

mod attachment;
pub mod error;
mod outbound_email_body;

pub use crate::attachment::{Attachment, AttachmentBuilder};
pub use crate::error::{ClientError, ParseError, StatusCode};
pub use crate::outbound_email_body::{
    MAX_RECIPIENTS, OutboundEmailBody, OutboundEmailBodyBuilder, TrackLink,
};
pub use reqwest::Url;
pub use secrecy::{ExposeSecret, SecretString};
pub use watfoe_primitives::{Email, EmailError};

use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::time::Duration;

/// Default Postmark API base URL.
pub const DEFAULT_BASE_URL: &str = "https://api.postmarkapp.com/";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
/// Maximum number of emails allowed in a single `/email/batch` request.
pub const MAX_BATCH_SIZE: usize = 500;
/// Maximum serialized payload size (10 MB) for a single Postmark email.
pub const MAX_MESSAGE_BYTES: usize = 10 * 1024 * 1024;
/// Maximum serialized payload size (50 MB) for a Postmark batch request.
pub const MAX_BATCH_BYTES: usize = 50 * 1024 * 1024;

/// Asynchronous HTTP client for sending emails via Postmark.
#[derive(Clone, Debug)]
pub struct Client {
    http_client: reqwest::Client,
    base_url: Url,
    sender: Email,
    auth_token: SecretString,
    timeout: Duration,
}

/// Builder for configuring and constructing a [`Client`].
#[derive(Debug, Clone, Default)]
pub struct ClientBuilder {
    http_client: Option<reqwest::Client>,
    base_url: Option<Url>,
    sender: Option<Email>,
    auth_token: Option<SecretString>,
    timeout: Option<Duration>,
}

impl ClientBuilder {
    /// Creates a new [`ClientBuilder`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a custom Postmark API base URL (defaults to [`DEFAULT_BASE_URL`]).
    #[must_use]
    pub fn base_url(mut self, url: Url) -> Self {
        self.base_url = Some(url);
        self
    }

    /// Sets the default `From` email address used when an [`OutboundEmailBody`]
    /// does not specify a per-message override.
    #[must_use]
    pub fn sender(mut self, sender: Email) -> Self {
        self.sender = Some(sender);
        self
    }

    /// Sets the Postmark server API token (`X-Postmark-Server-Token`).
    #[must_use]
    pub fn auth_token(mut self, token: SecretString) -> Self {
        self.auth_token = Some(token);
        self
    }

    /// Sets the request timeout (defaults to 10 seconds).
    ///
    /// Note: When a custom [`http_client`](Self::http_client) is supplied, that
    /// client's own timeout configuration takes precedence for transport-level
    /// timeouts.
    #[must_use]
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Supplies a pre-configured `reqwest::Client` (for custom TLS, proxies,
    /// or shared connection pooling).
    #[must_use]
    pub fn http_client(mut self, client: reqwest::Client) -> Self {
        self.http_client = Some(client);
        self
    }

    /// Builds the [`Client`].
    ///
    /// # Errors
    /// Returns [`ClientError::Configuration`] if `sender` or `auth_token` is
    /// missing, or [`ClientError::Reqwest`] if constructing the HTTP client fails.
    pub fn build(self) -> Result<Client, ClientError> {
        let mut base_url = match self.base_url {
            Some(url) => url,
            None => Url::parse(DEFAULT_BASE_URL).map_err(|e| {
                ClientError::Configuration(format!("Postmark default base URL is invalid: {e}"))
            })?,
        };

        // Ensure trailing slash so relative endpoint joins preserve path prefixes.
        if !base_url.path().ends_with('/') {
            base_url.set_path(&format!("{}/", base_url.path()));
        }

        let sender = self.sender.ok_or_else(|| {
            ClientError::Configuration("Postmark sender email is required".to_string())
        })?;
        let auth_token = self.auth_token.ok_or_else(|| {
            ClientError::Configuration("Postmark auth token is required".to_string())
        })?;

        let timeout = self.timeout.unwrap_or(DEFAULT_TIMEOUT);

        let http_client = match self.http_client {
            Some(client) => client,
            None => reqwest::Client::builder()
                .timeout(timeout)
                .build()
                .map_err(ClientError::Reqwest)?,
        };

        Ok(Client {
            http_client,
            base_url,
            sender,
            auth_token,
            timeout,
        })
    }
}

impl Client {
    /// Returns a new [`ClientBuilder`].
    #[must_use]
    pub fn builder() -> ClientBuilder {
        ClientBuilder::new()
    }

    /// Sends a single outbound email via `POST /email`.
    ///
    /// # Errors
    /// Returns a [`ClientError`] if serialization exceeds [`MAX_MESSAGE_BYTES`],
    /// the request times out, authentication fails (`401`), the server returns a
    /// non-2xx status, or response parsing fails.
    #[tracing::instrument(name = "Send email using postmark client", skip(self, body))]
    pub async fn send(
        &self,
        body: &OutboundEmailBody,
    ) -> Result<SendEmailResponse, ClientError> {
        let request = SendEmailRequest::from_body(body, &self.sender);
        let payload = serde_json::to_vec(&request).map_err(ClientError::Serde)?;
        if payload.len() > MAX_MESSAGE_BYTES {
            return Err(ClientError::InvalidAttachment(format!(
                "Serialized email payload ({} bytes) exceeds Postmark's 10 MB limit",
                payload.len()
            )));
        }

        self.post_json("email", payload).await
    }

    /// Sends up to [`MAX_BATCH_SIZE`] (500) outbound emails via `POST /email/batch`.
    ///
    /// Note that Postmark returns HTTP `200 OK` even when individual messages in
    /// the batch fail validation; inspect [`SendEmailResponse::is_ok`] and
    /// [`SendEmailResponse::error_code`] on each item in the returned `Vec`.
    ///
    /// # Errors
    /// Returns a [`ClientError`] if `bodies.len() > MAX_BATCH_SIZE`, the
    /// serialized batch exceeds [`MAX_BATCH_BYTES`], the request times out,
    /// authentication fails (`401`), the server returns a non-2xx status, or
    /// response parsing fails.
    #[tracing::instrument(name = "Send batch emails using postmark client", skip(self, bodies))]
    pub async fn send_batch(
        &self,
        bodies: &[OutboundEmailBody],
    ) -> Result<Vec<SendEmailResponse>, ClientError> {
        if bodies.is_empty() {
            return Ok(vec![]);
        }

        if bodies.len() > MAX_BATCH_SIZE {
            return Err(ClientError::Configuration(format!(
                "Batch size exceeds maximum allowed ({MAX_BATCH_SIZE})"
            )));
        }

        let requests: Vec<SendEmailRequest<'_>> = bodies
            .iter()
            .map(|body| SendEmailRequest::from_body(body, &self.sender))
            .collect();

        let payload = serde_json::to_vec(&requests).map_err(ClientError::Serde)?;
        if payload.len() > MAX_BATCH_BYTES {
            return Err(ClientError::InvalidAttachment(format!(
                "Serialized batch payload ({} bytes) exceeds Postmark's 50 MB limit",
                payload.len()
            )));
        }

        self.post_json("email/batch", payload).await
    }

    async fn post_json<T: DeserializeOwned>(
        &self,
        endpoint: &str,
        payload: Vec<u8>,
    ) -> Result<T, ClientError> {
        let url = self
            .base_url
            .join(endpoint)
            .map_err(|err| ClientError::Configuration(format!("Postmark invalid URL: {err}")))?;

        let resp = self
            .http_client
            .post(url)
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header("X-Postmark-Server-Token", self.auth_token.expose_secret())
            .body(payload)
            .send()
            .await
            .map_err(|err| self.map_reqwest_error("send request", err))?;

        let status_code = resp.status();
        let message = resp
            .text()
            .await
            .map_err(|err| self.map_reqwest_error("read response body", err))?;

        if status_code.is_success() {
            serde_json::from_str(&message).map_err(|err| {
                tracing::error!("Postmark: failed to parse response: {err}");
                ClientError::Serde(err)
            })
        } else if status_code == StatusCode::UNAUTHORIZED {
            Err(ClientError::Authentication(message))
        } else {
            Err(ClientError::ServerResponse {
                status_code,
                message,
            })
        }
    }

    fn map_reqwest_error(&self, phase: &str, err: reqwest::Error) -> ClientError {
        tracing::error!("Postmark: failed to {phase}: {err}");
        if err.is_timeout() {
            ClientError::Timeout(self.timeout)
        } else {
            ClientError::Reqwest(err)
        }
    }
}

fn join_emails<'a>(emails: &'a [Email]) -> Option<Cow<'a, str>> {
    match emails {
        [] => None,
        [single] => Some(Cow::Borrowed(single.as_ref())),
        many => Some(Cow::Owned(
            many.iter()
                .map(AsRef::as_ref)
                .collect::<Vec<_>>()
                .join(", "),
        )),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct SendEmailRequest<'a> {
    from: &'a str,
    to: Cow<'a, str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<Cow<'a, str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<Cow<'a, str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tag: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    html_body: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text_body: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadata: Option<&'a BTreeMap<String, String>>,
    track_opens: bool,
    track_links: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<&'a [Attachment]>,
}

impl<'a> SendEmailRequest<'a> {
    fn from_body(request: &'a OutboundEmailBody, default_from: &'a Email) -> Self {
        let from = request.from.as_ref().unwrap_or(default_from).as_ref();
        let to = join_emails(&request.to).unwrap_or(Cow::Borrowed(""));
        let cc = request.cc.as_deref().and_then(join_emails);
        let bcc = request.bcc.as_deref().and_then(join_emails);

        SendEmailRequest {
            from,
            to,
            cc,
            bcc,
            subject: request.subject.as_deref(),
            tag: request.tag.as_deref(),
            html_body: request.html_body.as_deref(),
            text_body: request.text_body.as_deref(),
            reply_to: request.reply_to.as_ref().map(AsRef::as_ref),
            metadata: request.metadata.as_ref(),
            track_opens: request.track_opens,
            track_links: request.track_links.as_str(),
            attachments: request.attachments.as_deref(),
        }
    }
}

/// Response returned by Postmark for a single email (or each item in a batch).
#[derive(Clone, Debug, Eq, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SendEmailResponse {
    #[serde(default)]
    error_code: i32,
    #[serde(default)]
    message: String,
    #[serde(rename = "MessageID", default)]
    message_id: Option<String>,
    #[serde(default)]
    submitted_at: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

impl SendEmailResponse {
    /// Returns the Postmark API error code (`0` indicates success).
    #[must_use]
    pub fn error_code(&self) -> i32 {
        self.error_code
    }

    /// Returns `true` when Postmark accepted the email (`error_code == 0`).
    #[must_use]
    pub fn is_ok(&self) -> bool {
        self.error_code == 0
    }

    /// Returns the Postmark response message (e.g. `"OK"` or an error description).
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Returns the Postmark message ID, if present.
    #[must_use]
    pub fn message_id(&self) -> Option<&str> {
        self.message_id.as_deref()
    }

    /// Returns the ISO-8601 submission timestamp, if present.
    #[must_use]
    pub fn submitted_at(&self) -> Option<&str> {
        self.submitted_at.as_deref()
    }

    /// Returns the recipient string echoed by Postmark, if present.
    #[must_use]
    pub fn to(&self) -> Option<&str> {
        self.to.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_internal_request_conversion_and_wire_format() {
        let to1 = Email::parse("recipient1@example.com").unwrap();
        let to2 = Email::parse("recipient2@example.com").unwrap();
        let cc1 = Email::parse("cc1@example.com").unwrap();
        let cc2 = Email::parse("cc2@example.com").unwrap();
        let bcc1 = Email::parse("bcc1@example.com").unwrap();
        let attachment = Attachment::builder()
            .name("doc.txt")
            .content(b"hello".to_vec())
            .content_type("text/plain")
            .build()
            .unwrap();

        let request = OutboundEmailBody::builder(to1)
            .add_to(to2)
            .subject("Test Subject")
            .html_body("<p>HTML Content</p>")
            .text_body("Text Content")
            .cc(vec![cc1, cc2])
            .bcc(vec![bcc1])
            .add_metadata("env", "test")
            .attachments(vec![attachment])
            .build()
            .unwrap();

        let from = Email::parse("from@example.com").unwrap();
        let internal = SendEmailRequest::from_body(&request, &from);
        let json = serde_json::to_value(&internal).unwrap();

        assert_eq!(json["From"], "from@example.com");
        assert_eq!(json["To"], "recipient1@example.com, recipient2@example.com");
        assert_eq!(json["Cc"], "cc1@example.com, cc2@example.com");
        assert_eq!(json["Bcc"], "bcc1@example.com");
        assert_eq!(json["Subject"], "Test Subject");
        assert_eq!(json["HtmlBody"], "<p>HTML Content</p>");
        assert_eq!(json["TextBody"], "Text Content");
        assert_eq!(json["Metadata"]["env"], "test");
        assert_eq!(json["TrackOpens"], true);
        assert_eq!(json["TrackLinks"], "HtmlAndText");
        assert_eq!(json["Attachments"][0]["Name"], "doc.txt");
        assert!(json["Attachments"][0].get("ContentID").is_none());
    }

    #[test]
    fn test_from_override_takes_precedence() {
        let to = Email::parse("to@example.com").unwrap();
        let override_from = Email::parse("override@example.com").unwrap();
        let default_from = Email::parse("default@example.com").unwrap();

        let body = OutboundEmailBody::builder(to)
            .from(override_from)
            .text_body("Hi")
            .build()
            .unwrap();

        let req = SendEmailRequest::from_body(&body, &default_from);
        assert_eq!(req.from, "override@example.com");
    }

    #[test]
    fn test_client_builder_defaults_and_validation() {
        let sender = Email::parse("sender@example.com").unwrap();

        // Missing sender
        assert!(matches!(
            Client::builder()
                .auth_token(SecretString::from("token"))
                .build(),
            Err(ClientError::Configuration(_))
        ));

        // Missing auth token
        assert!(matches!(
            Client::builder().sender(sender.clone()).build(),
            Err(ClientError::Configuration(_))
        ));

        // Default base_url and timeout
        let client = Client::builder()
            .sender(sender.clone())
            .auth_token(SecretString::from("token"))
            .build()
            .unwrap();
        assert_eq!(client.base_url.as_str(), DEFAULT_BASE_URL);
        assert_eq!(client.timeout, DEFAULT_TIMEOUT);

        // Base URL with path prefix preserves prefix when joining endpoints
        let prefixed = Client::builder()
            .base_url(Url::parse("https://proxy.example.com/postmark").unwrap())
            .sender(sender)
            .auth_token(SecretString::from("token"))
            .build()
            .unwrap();
        assert_eq!(
            prefixed.base_url.join("email").unwrap().as_str(),
            "https://proxy.example.com/postmark/email"
        );
        assert_eq!(
            prefixed.base_url.join("email/batch").unwrap().as_str(),
            "https://proxy.example.com/postmark/email/batch"
        );
    }

    #[test]
    fn test_send_email_response_deserializes_success_and_partial_batch_error() {
        let ok_json = r#"{
            "To": "receiver@example.com",
            "SubmittedAt": "2026-06-06T12:00:00Z",
            "MessageID": "b7bc2f4a-e38e-4336-af7d-e6c392c2f817",
            "ErrorCode": 0,
            "Message": "OK"
        }"#;
        let ok: SendEmailResponse = serde_json::from_str(ok_json).unwrap();
        assert!(ok.is_ok());
        assert_eq!(ok.error_code(), 0);
        assert_eq!(ok.message(), "OK");
        assert_eq!(ok.message_id(), Some("b7bc2f4a-e38e-4336-af7d-e6c392c2f817"));
        assert_eq!(ok.submitted_at(), Some("2026-06-06T12:00:00Z"));
        assert_eq!(ok.to(), Some("receiver@example.com"));

        let err_json = r#"{
            "ErrorCode": 300,
            "Message": "Invalid 'From' address",
            "SubmittedAt": null
        }"#;
        let failed: SendEmailResponse = serde_json::from_str(err_json).unwrap();
        assert!(!failed.is_ok());
        assert_eq!(failed.error_code(), 300);
        assert_eq!(failed.message(), "Invalid 'From' address");
        assert_eq!(failed.message_id(), None);
        assert_eq!(failed.submitted_at(), None);
        assert_eq!(failed.to(), None);
    }
}
