//! Email attachment types and builder.

use crate::error::ClientError;
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;

/// Builder for constructing an [`Attachment`].
#[derive(Clone, Default)]
pub struct AttachmentBuilder {
    name: Option<String>,
    content: Option<Vec<u8>>,
    content_type: Option<String>,
    content_id: Option<String>,
}

impl fmt::Debug for AttachmentBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachmentBuilder")
            .field("name", &self.name)
            .field("content_bytes", &self.content.as_ref().map(Vec::len))
            .field("content_type", &self.content_type)
            .field("content_id", &self.content_id)
            .finish()
    }
}

impl AttachmentBuilder {
    /// Creates a new empty [`AttachmentBuilder`].
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the attachment filename displayed to the recipient.
    #[must_use]
    pub fn name(mut self, name: impl Into<String>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Sets the raw binary content of the attachment (base64-encoded during [`build`](Self::build)).
    #[must_use]
    pub fn content(mut self, content: Vec<u8>) -> Self {
        self.content = Some(content);
        self
    }

    /// Sets the MIME content type (e.g. `"application/pdf"`).
    #[must_use]
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    /// Sets the optional `ContentID` used for inline HTML images (e.g. `"cid:logo"`).
    #[must_use]
    pub fn content_id(mut self, content_id: impl Into<String>) -> Self {
        self.content_id = Some(content_id.into());
        self
    }

    /// Builds the [`Attachment`], base64-encoding its binary payload.
    ///
    /// # Errors
    /// Returns [`ClientError::InvalidAttachment`] if `name`, `content`, or
    /// `content_type` was not provided.
    pub fn build(self) -> Result<Attachment, ClientError> {
        let name = self.name.ok_or_else(|| {
            ClientError::InvalidAttachment("attachment name is required".to_string())
        })?;
        let content = self.content.ok_or_else(|| {
            ClientError::InvalidAttachment("attachment content is required".to_string())
        })?;
        let content_type = self.content_type.ok_or_else(|| {
            ClientError::InvalidAttachment("attachment content type is required".to_string())
        })?;

        Ok(Attachment {
            name,
            content: base64::engine::general_purpose::STANDARD.encode(content),
            content_type,
            content_id: self.content_id,
        })
    }
}

/// A Postmark email attachment whose binary payload is base64-encoded.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "PascalCase")]
pub struct Attachment {
    name: String,
    content: String,
    content_type: String,
    #[serde(rename = "ContentID", skip_serializing_if = "Option::is_none")]
    content_id: Option<String>,
}

impl fmt::Debug for Attachment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Attachment")
            .field("name", &self.name)
            .field("content_base64_len", &self.content.len())
            .field("content_type", &self.content_type)
            .field("content_id", &self.content_id)
            .finish()
    }
}

impl Attachment {
    /// Returns a new [`AttachmentBuilder`].
    #[must_use]
    pub fn builder() -> AttachmentBuilder {
        AttachmentBuilder::new()
    }

    /// Asynchronously reads a file from disk using [`tokio::fs::read`] and builds
    /// an [`Attachment`] with a MIME type guessed from its path, falling back to
    /// `application/octet-stream` if no extension is present or recognized.
    ///
    /// # Errors
    /// Returns [`ClientError::Io`] if reading the file fails.
    pub async fn from_file(
        name: impl Into<String>,
        path: impl AsRef<Path>,
    ) -> Result<Self, ClientError> {
        let path = path.as_ref();
        let content = tokio::fs::read(path).await.map_err(ClientError::Io)?;
        let content_type = mime_guess::from_path(path)
            .first_or_octet_stream()
            .to_string();

        Self::builder()
            .name(name)
            .content(content)
            .content_type(content_type)
            .build()
    }

    /// Returns the attachment filename.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the base64-encoded content string.
    #[must_use]
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Returns the MIME content type.
    #[must_use]
    pub fn content_type(&self) -> &str {
        &self.content_type
    }

    /// Returns the optional inline `ContentID`.
    #[must_use]
    pub fn content_id(&self) -> Option<&str> {
        self.content_id.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn builder_encodes_content_and_omits_none_content_id() {
        let attachment = Attachment::builder()
            .name("hello.txt")
            .content(b"hello world".to_vec())
            .content_type("text/plain")
            .build()
            .unwrap();

        assert_eq!(attachment.name(), "hello.txt");
        assert_eq!(attachment.content(), "aGVsbG8gd29ybGQ=");
        assert_eq!(attachment.content_type(), "text/plain");
        assert_eq!(attachment.content_id(), None);

        let serialized = serde_json::to_value(&attachment).unwrap();
        assert_eq!(serialized["Name"], "hello.txt");
        assert_eq!(serialized["Content"], "aGVsbG8gd29ybGQ=");
        assert_eq!(serialized["ContentType"], "text/plain");
        assert!(serialized.get("ContentID").is_none());
    }

    #[test]
    fn builder_includes_content_id_when_set() {
        let attachment = Attachment::builder()
            .name("logo.png")
            .content(vec![1, 2, 3])
            .content_type("image/png")
            .content_id("cid:logo")
            .build()
            .unwrap();

        let serialized = serde_json::to_value(&attachment).unwrap();
        assert_eq!(serialized["ContentID"], "cid:logo");
    }

    #[test]
    fn builder_returns_invalid_attachment_for_missing_fields() {
        assert!(matches!(
            Attachment::builder()
                .content(vec![1])
                .content_type("text/plain")
                .build(),
            Err(ClientError::InvalidAttachment(_))
        ));
        assert!(matches!(
            Attachment::builder()
                .name("a.txt")
                .content_type("text/plain")
                .build(),
            Err(ClientError::InvalidAttachment(_))
        ));
        assert!(matches!(
            Attachment::builder().name("a.txt").content(vec![1]).build(),
            Err(ClientError::InvalidAttachment(_))
        ));
    }

    #[tokio::test]
    async fn from_file_reads_with_and_without_extension() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("postmark_client_test_{unique}"));
        tokio::fs::create_dir_all(&dir).await.unwrap();

        let txt_path = dir.join("note.txt");
        tokio::fs::write(&txt_path, b"hello").await.unwrap();
        let txt_attachment = Attachment::from_file("note.txt", &txt_path).await.unwrap();
        assert_eq!(txt_attachment.content_type(), "text/plain");
        assert_eq!(txt_attachment.content(), "aGVsbG8=");

        let no_ext_path = dir.join("README");
        tokio::fs::write(&no_ext_path, b"binary").await.unwrap();
        let no_ext_attachment = Attachment::from_file("README", &no_ext_path).await.unwrap();
        assert_eq!(no_ext_attachment.content_type(), "application/octet-stream");

        let missing = Attachment::from_file("missing", dir.join("does-not-exist")).await;
        assert!(matches!(missing, Err(ClientError::Io(_))));

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }
}
