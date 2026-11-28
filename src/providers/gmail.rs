//! Gmail API provider.
//!
//! Sends emails through Gmail's API using RFC 2822 formatted messages via media upload.
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::GmailMailer;
//!
//! // Create with OAuth2 access token
//! let mailer = GmailMailer::new("your-access-token");
//! ```
//!
//! ## Authentication
//!
//! Gmail requires an OAuth2 access token with one of these scopes:
//! - `https://www.googleapis.com/auth/gmail.send` (recommended, minimal permissions)
//! - `https://www.googleapis.com/auth/gmail.compose`
//! - `https://www.googleapis.com/auth/gmail.modify`
//! - `https://mail.google.com/` (full access)
//!
//! The token must be obtained through Google's OAuth2 flow. Common approaches:
//!
//! - Service account with domain-wide delegation
//! - OAuth2 web/desktop flow for user consent
//! - Google Cloud Application Default Credentials
//!
//! This provider does NOT handle token refresh - you must provide a valid access token.
//!
//! ## Technical Details
//!
//! This provider uses Gmail's media upload endpoint with `uploadType=media` and
//! `Content-Type: message/rfc822`. The RFC 2822 message is built using lettre
//! (shared with the SMTP provider).
//!
//! ## Inline attachments
//!
//! If an inline attachment's filename contains whitespace, non-ASCII characters,
//! or MIME delimiters, set an explicit [`Attachment::content_id`](crate::Attachment::content_id)
//! such as `logo.png`. Use that ID in the HTML `cid:` URL.

use async_trait::async_trait;
use reqwest::Client;
use serde::Deserialize;

use crate::email::PreparedEmail;
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

use super::lettre_mime::build_message;

const GMAIL_API_URL: &str =
    "https://www.googleapis.com/upload/gmail/v1/users/me/messages/send?uploadType=media";

/// Gmail API email provider.
#[must_use = "GmailMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct GmailMailer {
    access_token: String,
    client: super::HttpClient,
    base_url: String,
}

impl GmailMailer {
    /// Create a new Gmail mailer with an OAuth2 access token.
    ///
    /// # Arguments
    ///
    /// * `access_token` - OAuth2 access token with `gmail.send` scope
    pub fn new(access_token: impl Into<String>) -> Self {
        Self {
            access_token: access_token.into(),
            client: super::default_http_client(),
            base_url: GMAIL_API_URL.to_string(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(access_token: impl Into<String>, client: Client) -> Self {
        Self {
            access_token: access_token.into(),
            client: client.into(),
            base_url: GMAIL_API_URL.to_string(),
        }
    }

    /// Set a custom base URL (for testing).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for GmailMailer {
    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let message = build_message(email).await?;

        // Convert lettre Message to RFC 2822 bytes
        let raw_message = message.formatted();

        let response = self
            .client
            .post(&self.base_url)
            .header("Content-Type", "message/rfc822")
            .bearer_auth(&self.access_token)
            .body(raw_message)
            .send()
            .await?;

        let status = response.status();

        if status.is_success() {
            let result: GmailResponse = super::read_bounded_json(response, "gmail").await?;
            Ok(DeliveryResult::with_response(
                result.id.clone(),
                serde_json::json!({
                    "provider": "gmail",
                    "id": result.id,
                    "threadId": result.thread_id,
                    "labelIds": result.label_ids,
                }),
            ))
        } else {
            let bytes = super::read_bounded_bytes(response, "gmail").await?;
            Err(parse_gmail_error(&bytes, status.as_u16()))
        }
    }

    fn provider_name(&self) -> &'static str {
        "gmail"
    }
}

// ============================================================================
// Gmail API Types
// ============================================================================

fn parse_gmail_error(bytes: &[u8], status_code: u16) -> MailError {
    let Ok(envelope) = serde_json::from_slice::<GmailErrorEnvelope>(bytes) else {
        return super::unparseable_json_error("gmail", status_code);
    };

    let code = super::safe_code_token(envelope.error.status.as_deref())
        .map(str::to_owned)
        .or_else(|| {
            envelope
                .error
                .errors
                .iter()
                .find_map(|item| super::safe_code_token(item.reason.as_deref()))
                .map(str::to_owned)
        })
        .or_else(|| envelope.error.code.map(|code| code.to_string()));

    match code {
        Some(code) => MailError::provider_with_code(
            "gmail",
            code.clone(),
            format!("[{code}] request rejected (HTTP {status_code})"),
            Some(status_code),
        ),
        None => MailError::provider_with_status(
            "gmail",
            format!("request rejected (HTTP {status_code})"),
            status_code,
        ),
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GmailResponse {
    id: String,
    thread_id: String,
    #[serde(default)]
    label_ids: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct GmailErrorEnvelope {
    error: GmailErrorBody,
}

#[derive(Debug, Deserialize)]
struct GmailErrorBody {
    #[serde(default)]
    code: Option<u16>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    errors: Vec<GmailErrorItem>,
}

#[derive(Debug, Deserialize)]
struct GmailErrorItem {
    #[serde(default)]
    reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Attachment, Email};

    #[tokio::test]
    async fn build_message_invalid_attachment_content_type_uses_octet_stream() {
        let email = Email::new()
            .from("tony.stark@example.com")
            .to("steve.rogers@example.com")
            .subject("Hello, Avengers!")
            .text_body("Hello")
            .attachment(
                Attachment::from_bytes("payload.bin", vec![0, 1, 2])
                    .content_type("not a valid MIME type"),
            );

        let message = build_message(&email).await.unwrap();
        let raw = String::from_utf8(message.formatted()).unwrap();

        assert!(raw.contains("Content-Type: application/octet-stream"));
        assert!(!raw.contains("Content-Type: text/plain; name=payload.bin"));
    }
}
