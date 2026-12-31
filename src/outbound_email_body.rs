//! Outbound email payload types and builder.

use crate::Email;
use crate::attachment::Attachment;
use crate::error::ClientError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Maximum combined recipients (`To` + `Cc` + `Bcc`) allowed per Postmark email.
pub const MAX_RECIPIENTS: usize = 50;

/// Link-tracking behavior for outbound Postmark emails.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TrackLink {
    /// Do not replace links for click tracking.
    None,
    /// Track links in both HTML and plain-text bodies (Postmark default here).
    #[default]
    HtmlAndText,
    /// Track links in the HTML body only.
    HtmlOnly,
    /// Track links in the plain-text body only.
    TextOnly,
}

impl TrackLink {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            TrackLink::None => "None",
            TrackLink::HtmlAndText => "HtmlAndText",
            TrackLink::HtmlOnly => "HtmlOnly",
            TrackLink::TextOnly => "TextOnly",
        }
    }
}

/// A validated outbound email ready to send via [`crate::Client`].
#[derive(Clone, PartialEq, Eq)]
pub struct OutboundEmailBody {
    pub(crate) from: Option<Email>,
    pub(crate) to: Vec<Email>,
    pub(crate) subject: Option<String>,
    pub(crate) cc: Option<Vec<Email>>,
    pub(crate) bcc: Option<Vec<Email>>,
    pub(crate) tag: Option<String>,
    pub(crate) html_body: Option<String>,
    pub(crate) text_body: Option<String>,
    pub(crate) reply_to: Option<Email>,
    pub(crate) metadata: Option<BTreeMap<String, String>>,
    pub(crate) track_opens: bool,
    pub(crate) track_links: TrackLink,
    pub(crate) attachments: Option<Vec<Attachment>>,
}

impl fmt::Debug for OutboundEmailBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutboundEmailBody")
            .field("from", &self.from)
            .field("to", &self.to)
            .field("cc_count", &self.cc.as_ref().map_or(0, Vec::len))
            .field("bcc_count", &self.bcc.as_ref().map_or(0, Vec::len))
            .field("has_subject", &self.subject.is_some())
            .field("tag", &self.tag)
            .field("html_body_len", &self.html_body.as_ref().map(String::len))
            .field("text_body_len", &self.text_body.as_ref().map(String::len))
            .field("reply_to", &self.reply_to)
            .field(
                "metadata_keys",
                &self.metadata.as_ref().map(BTreeMap::len),
            )
            .field("track_opens", &self.track_opens)
            .field("track_links", &self.track_links)
            .field(
                "attachments_count",
                &self.attachments.as_ref().map_or(0, Vec::len),
            )
            .finish()
    }
}

impl OutboundEmailBody {
    /// Starts building an outbound email for a single primary recipient.
    #[must_use]
    pub fn builder(to: Email) -> OutboundEmailBodyBuilder {
        OutboundEmailBodyBuilder::new(to)
    }

    /// Starts building an outbound email for multiple primary `To` recipients.
    #[must_use]
    pub fn builder_many(to: Vec<Email>) -> OutboundEmailBodyBuilder {
        OutboundEmailBodyBuilder::new_many(to)
    }

    /// Returns the per-message sender override, if set.
    #[must_use]
    pub fn from(&self) -> Option<&Email> {
        self.from.as_ref()
    }

    /// Returns the primary `To` recipients.
    #[must_use]
    pub fn to(&self) -> &[Email] {
        &self.to
    }

    /// Returns the subject line, if set.
    #[must_use]
    pub fn subject(&self) -> Option<&str> {
        self.subject.as_deref()
    }

    /// Returns the `Cc` recipients, if any.
    #[must_use]
    pub fn cc(&self) -> Option<&[Email]> {
        self.cc.as_deref()
    }

    /// Returns the `Bcc` recipients, if any.
    #[must_use]
    pub fn bcc(&self) -> Option<&[Email]> {
        self.bcc.as_deref()
    }

    /// Returns the Postmark tag, if set.
    #[must_use]
    pub fn tag(&self) -> Option<&str> {
        self.tag.as_deref()
    }

    /// Returns the HTML body, if set.
    #[must_use]
    pub fn html_body(&self) -> Option<&str> {
        self.html_body.as_deref()
    }

    /// Returns the plain-text body, if set.
    #[must_use]
    pub fn text_body(&self) -> Option<&str> {
        self.text_body.as_deref()
    }

    /// Returns the `ReplyTo` address, if set.
    #[must_use]
    pub fn reply_to(&self) -> Option<&Email> {
        self.reply_to.as_ref()
    }

    /// Returns the custom metadata map, if set.
    #[must_use]
    pub fn metadata(&self) -> Option<&BTreeMap<String, String>> {
        self.metadata.as_ref()
    }

    /// Returns whether open tracking is enabled.
    #[must_use]
    pub fn track_opens(&self) -> bool {
        self.track_opens
    }

    /// Returns the configured link-tracking mode.
    #[must_use]
    pub fn track_links(&self) -> TrackLink {
        self.track_links
    }

    /// Returns the attachments, if any.
    #[must_use]
    pub fn attachments(&self) -> Option<&[Attachment]> {
        self.attachments.as_deref()
    }
}

/// Builder for constructing a validated [`OutboundEmailBody`].
#[derive(Debug, Clone)]
pub struct OutboundEmailBodyBuilder {
    from: Option<Email>,
    to: Vec<Email>,
    subject: Option<String>,
    cc: Option<Vec<Email>>,
    bcc: Option<Vec<Email>>,
    tag: Option<String>,
    html_body: Option<String>,
    text_body: Option<String>,
    reply_to: Option<Email>,
    metadata: Option<BTreeMap<String, String>>,
    track_opens: bool,
    track_links: TrackLink,
    attachments: Option<Vec<Attachment>>,
}

impl OutboundEmailBodyBuilder {
    /// Creates a builder with a single primary recipient.
    #[must_use]
    pub fn new(to: Email) -> Self {
        Self::new_many(vec![to])
    }

    /// Creates a builder with multiple primary recipients.
    #[must_use]
    pub fn new_many(to: Vec<Email>) -> Self {
        Self {
            from: None,
            to,
            subject: None,
            html_body: None,
            text_body: None,
            cc: None,
            bcc: None,
            tag: None,
            reply_to: None,
            metadata: None,
            track_opens: true,
            track_links: TrackLink::HtmlAndText,
            attachments: None,
        }
    }

    /// Overrides the client's default `From` address for this email.
    #[must_use]
    pub fn from(mut self, from: Email) -> Self {
        self.from = Some(from);
        self
    }

    /// Adds an additional primary `To` recipient.
    #[must_use]
    pub fn add_to(mut self, to: Email) -> Self {
        self.to.push(to);
        self
    }

    /// Sets the email subject line.
    #[must_use]
    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// Sets the HTML message body.
    #[must_use]
    pub fn html_body(mut self, html_body: impl Into<String>) -> Self {
        self.html_body = Some(html_body.into());
        self
    }

    /// Sets the plain-text message body.
    #[must_use]
    pub fn text_body(mut self, text_body: impl Into<String>) -> Self {
        self.text_body = Some(text_body.into());
        self
    }

    /// Sets the `Cc` recipients.
    #[must_use]
    pub fn cc(mut self, cc: Vec<Email>) -> Self {
        self.cc = Some(cc);
        self
    }

    /// Sets the `Bcc` recipients.
    #[must_use]
    pub fn bcc(mut self, bcc: Vec<Email>) -> Self {
        self.bcc = Some(bcc);
        self
    }

    /// Sets the Postmark categorization tag.
    #[must_use]
    pub fn tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Sets the `ReplyTo` email address.
    #[must_use]
    pub fn reply_to(mut self, reply_to: Email) -> Self {
        self.reply_to = Some(reply_to);
        self
    }

    /// Sets custom Postmark metadata key-value pairs.
    #[must_use]
    pub fn metadata(mut self, metadata: BTreeMap<String, String>) -> Self {
        self.metadata = Some(metadata);
        self
    }

    /// Inserts a single metadata key-value pair.
    #[must_use]
    pub fn add_metadata(
        mut self,
        key: impl Into<String>,
        value: impl Into<String>,
    ) -> Self {
        self.metadata
            .get_or_insert_with(BTreeMap::new)
            .insert(key.into(), value.into());
        self
    }

    /// Enables or disables open tracking (defaults to `true`).
    #[must_use]
    pub fn track_opens(mut self, track_opens: bool) -> Self {
        self.track_opens = track_opens;
        self
    }

    /// Sets the link-tracking behavior (defaults to [`TrackLink::HtmlAndText`]).
    #[must_use]
    pub fn track_links(mut self, track_links: TrackLink) -> Self {
        self.track_links = track_links;
        self
    }

    /// Sets the email attachments.
    #[must_use]
    pub fn attachments(mut self, attachments: Vec<Attachment>) -> Self {
        self.attachments = Some(attachments);
        self
    }

    /// Validates and builds the [`OutboundEmailBody`].
    ///
    /// # Errors
    /// Returns [`ClientError::Configuration`] if:
    /// - no `To` recipient was provided,
    /// - total recipients (`To` + `Cc` + `Bcc`) exceed [`MAX_RECIPIENTS`] (50), or
    /// - neither `html_body` nor `text_body` is provided (or both are empty).
    pub fn build(self) -> Result<OutboundEmailBody, ClientError> {
        if self.to.is_empty() {
            return Err(ClientError::Configuration(
                "at least one recipient is required".to_string(),
            ));
        }

        let cc = self.cc.filter(|list| !list.is_empty());
        let bcc = self.bcc.filter(|list| !list.is_empty());
        let attachments = self.attachments.filter(|list| !list.is_empty());
        let metadata = self.metadata.filter(|map| !map.is_empty());

        let total_recipients = self.to.len()
            + cc.as_ref().map_or(0, Vec::len)
            + bcc.as_ref().map_or(0, Vec::len);
        if total_recipients > MAX_RECIPIENTS {
            return Err(ClientError::Configuration(format!(
                "total recipients ({total_recipients}) exceed maximum allowed ({MAX_RECIPIENTS})"
            )));
        }

        let has_html = self.html_body.as_deref().is_some_and(|s| !s.is_empty());
        let has_text = self.text_body.as_deref().is_some_and(|s| !s.is_empty());
        if !has_html && !has_text {
            return Err(ClientError::Configuration(
                "at least one of html_body or text_body is required".to_string(),
            ));
        }

        Ok(OutboundEmailBody {
            from: self.from,
            to: self.to,
            subject: self.subject,
            cc,
            bcc,
            tag: self.tag,
            html_body: self.html_body,
            text_body: self.text_body,
            reply_to: self.reply_to,
            metadata,
            track_opens: self.track_opens,
            track_links: self.track_links,
            attachments,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_email_request_builder() {
        let to = Email::parse("to@example.com").unwrap();
        let cc_email = Email::parse("cc@example.com").unwrap();
        let reply_to = Email::parse("reply@example.com").unwrap();
        let from_override = Email::parse("override@example.com").unwrap();

        let request = OutboundEmailBody::builder(to)
            .from(from_override)
            .add_to(Email::parse("to2@example.com").unwrap())
            .subject("Test Subject")
            .html_body("<p>HTML Content</p>")
            .text_body("Text Content")
            .cc(vec![cc_email])
            .reply_to(reply_to)
            .tag("test-tag")
            .track_opens(false)
            .track_links(TrackLink::HtmlOnly)
            .add_metadata("key", "value")
            .build()
            .unwrap();

        assert_eq!(request.from().unwrap().as_ref(), "override@example.com");
        assert_eq!(request.subject(), Some("Test Subject"));
        assert_eq!(request.to().len(), 2);
        assert_eq!(request.to()[0].as_ref(), "to@example.com");
        assert_eq!(request.to()[1].as_ref(), "to2@example.com");
        assert_eq!(request.cc().unwrap()[0].as_ref(), "cc@example.com");
        assert_eq!(request.reply_to().unwrap().as_ref(), "reply@example.com");
        assert_eq!(request.tag(), Some("test-tag"));
        assert_eq!(
            request.metadata().unwrap().get("key").map(String::as_str),
            Some("value")
        );
        assert!(!request.track_opens());
        assert_eq!(request.track_links(), TrackLink::HtmlOnly);
    }

    #[test]
    fn builder_rejects_missing_body() {
        let to = Email::parse("to@example.com").unwrap();
        let result = OutboundEmailBody::builder(to).subject("No body").build();
        assert!(matches!(result, Err(ClientError::Configuration(_))));
    }

    #[test]
    fn builder_rejects_empty_recipients_and_over_limit() {
        let empty = OutboundEmailBody::builder_many(vec![])
            .text_body("hi")
            .build();
        assert!(matches!(empty, Err(ClientError::Configuration(_))));

        let too_many: Vec<Email> = (0..=MAX_RECIPIENTS)
            .map(|i| Email::parse(&format!("user{i}@example.com")).unwrap())
            .collect();
        let over_limit = OutboundEmailBody::builder_many(too_many)
            .text_body("hi")
            .build();
        assert!(matches!(over_limit, Err(ClientError::Configuration(_))));
    }

    #[test]
    fn empty_optional_lists_are_normalized_to_none() {
        let to = Email::parse("to@example.com").unwrap();
        let body = OutboundEmailBody::builder(to)
            .text_body("Hello")
            .cc(vec![])
            .bcc(vec![])
            .attachments(vec![])
            .metadata(BTreeMap::new())
            .build()
            .unwrap();

        assert!(body.cc().is_none());
        assert!(body.bcc().is_none());
        assert!(body.attachments().is_none());
        assert!(body.metadata().is_none());
    }

    #[test]
    fn debug_does_not_leak_body_or_raw_email() {
        let to = Email::parse("private.person@example.com").unwrap();
        let body = OutboundEmailBody::builder(to)
            .subject("Super Secret Subject")
            .text_body("Top secret message body")
            .build()
            .unwrap();

        let debug_str = format!("{body:?}");
        assert!(!debug_str.contains("private.person"));
        assert!(!debug_str.contains("Super Secret Subject"));
        assert!(!debug_str.contains("Top secret message body"));
    }
}
