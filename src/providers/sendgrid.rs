//! SendGrid API provider.
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::SendGridMailer;
//!
//! let mailer = SendGridMailer::new("SG.xxxxx");
//! ```
//!
//! ## Provider Options
//!
//! SendGrid-specific options can be set via `provider_option`:
//!
//! ### Personalization Options
//!
//! ```rust,ignore
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("dynamic_template_data", json!({"name": "John"}))
//!     .provider_option("custom_args", json!({"campaign_id": "123"}))
//!     .provider_option("substitutions", json!({"-name-": "John"}));
//! ```
//!
//! ### Body Options
//!
//! ```rust,ignore
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("template_id", "d-xxxxx")
//!     .provider_option("categories", vec!["welcome", "user"])
//!     .provider_option("asm", json!({"group_id": 1, "groups_to_display": [1, 2, 3]}))
//!     .provider_option("mail_settings", json!({"sandbox_mode": {"enable": true}}))
//!     .provider_option("tracking_settings", json!({"click_tracking": {"enable": true}}))
//!     .provider_option("send_at", 1617260400)
//!     .provider_option("batch_id", "batch-123")
//!     .provider_option("ip_pool_name", "my-pool");
//! ```
//!
//! ### Custom Personalizations
//!
//! For advanced use cases, you can override the entire personalizations array:
//!
//! ```rust,ignore
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .subject("Hello")
//!     .provider_option("personalizations", json!([
//!         {"to": [{"email": "user1@example.com"}], "subject": "Custom 1"},
//!         {"to": [{"email": "user2@example.com"}], "subject": "Custom 2"}
//!     ]));
//! ```

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Write;
use std::sync::Arc;

use async_trait::async_trait;
use flate2::write::GzEncoder;
use flate2::Compression;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::address::{normalize_email_to_ascii, validate_header_component, Address};
use crate::email::{validate_header_name, Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const SENDGRID_API_URL: &str = "https://api.sendgrid.com/v3";

/// SendGrid API email provider.
#[must_use = "SendGridMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct SendGridMailer {
    api_key: String,
    client: super::HttpClient,
    base_url: String,
    compress: bool,
}

impl SendGridMailer {
    /// Create a new SendGrid mailer with the given API key.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            client: super::default_http_client(),
            base_url: SENDGRID_API_URL.to_string(),
            compress: false,
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(api_key: impl Into<String>, client: Client) -> Self {
        Self {
            api_key: api_key.into(),
            client: client.into(),
            base_url: SENDGRID_API_URL.to_string(),
            compress: false,
        }
    }

    /// Set a custom base URL (for testing).
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = url.into();
        self
    }

    /// Enable gzip compression for requests.
    pub fn compress(mut self, enabled: bool) -> Self {
        self.compress = enabled;
        self
    }

    async fn build_request<'a>(
        &self,
        email: &'a PreparedEmail,
    ) -> Result<SendGridRequest<'a>, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        // Reuse personalizations validated during prepare_email when available,
        // falling back to parse_personalizations if a generic PreparedEmail::new
        // was passed directly to deliver_prepared.
        let personalizations =
            if let Some(cached) = email.provider_state::<Vec<SendGridPersonalization>>() {
                Cow::Borrowed(cached.as_slice())
            } else if let Some(custom) = email.provider_options.get("personalizations") {
                Cow::Owned(parse_personalizations(custom)?)
            } else {
                if email.to.is_empty() {
                    return Err(MailError::MissingField("to"));
                }
                Cow::Owned(vec![self.build_personalization(email)?])
            };

        // Build content
        let mut content = Vec::new();
        if let Some(ref text) = email.text_body {
            content.push(SendGridContent {
                content_type: "text/plain".to_string(),
                value: text.clone(),
            });
        }
        if let Some(ref html) = email.html_body {
            content.push(SendGridContent {
                content_type: "text/html".to_string(),
                value: html.clone(),
            });
        }

        // Build reply_to or reply_to_list
        let (reply_to, reply_to_list) = if email.reply_to.len() > 1 {
            (
                None,
                Some(
                    email
                        .reply_to
                        .iter()
                        .map(sendgrid_address)
                        .collect::<Result<_, MailError>>()?,
                ),
            )
        } else {
            let reply_to = email.reply_to.first().map(sendgrid_address).transpose()?;
            (reply_to, None)
        };

        let mut request = SendGridRequest {
            personalizations,
            from: sendgrid_address(from)?,
            reply_to,
            reply_to_list,
            subject: email.subject.clone(),
            content: if content.is_empty() {
                None
            } else {
                Some(content)
            },
            attachments: None,
            headers: None,
            template_id: None,
            categories: None,
            asm: None,
            mail_settings: None,
            tracking_settings: None,
            send_at: None,
            batch_id: None,
            ip_pool_name: None,
        };

        // Add attachments
        if !email.attachments.is_empty() {
            let mut attachments = Vec::with_capacity(email.attachments.len());
            for a in &email.attachments {
                let (disposition, content_id) = match a.disposition {
                    crate::attachment::AttachmentType::Inline => {
                        // For inline attachments, use content_id if provided, else filename
                        let cid = a.content_id.clone().unwrap_or_else(|| a.filename.clone());
                        ("inline".to_string(), Some(cid))
                    }
                    crate::attachment::AttachmentType::Attachment => {
                        ("attachment".to_string(), None)
                    }
                };
                attachments.push(SendGridAttachment {
                    content: a.base64_data_async().await?,
                    filename: a.filename.clone(),
                    content_type: Some(a.content_type.clone()),
                    disposition: Some(disposition),
                    content_id,
                });
            }
            request.attachments = Some(attachments);
        }

        // Custom headers
        if !email.headers.is_empty() {
            request.headers = Some(email.headers.clone());
        }

        // Provider-specific body options
        if let Some(template_id) = email.provider_options.get("template_id") {
            request.template_id = template_id.as_str().map(|s| s.to_string());
        }
        if let Some(categories) = email.provider_options.get("categories") {
            request.categories = serde_json::from_value(categories.clone()).ok();
        }
        if let Some(asm) = email.provider_options.get("asm") {
            request.asm = Some(asm.clone());
        }
        if let Some(mail_settings) = email.provider_options.get("mail_settings") {
            request.mail_settings = Some(mail_settings.clone());
        }
        if let Some(tracking_settings) = email.provider_options.get("tracking_settings") {
            request.tracking_settings = Some(tracking_settings.clone());
        }
        if let Some(send_at) = email.provider_options.get("send_at") {
            request.send_at = send_at.as_i64();
        }
        if let Some(batch_id) = email.provider_options.get("batch_id") {
            request.batch_id = batch_id.as_str().map(|s| s.to_string());
        }
        if let Some(ip_pool_name) = email.provider_options.get("ip_pool_name") {
            request.ip_pool_name = ip_pool_name.as_str().map(|s| s.to_string());
        }

        Ok(request)
    }

    fn build_personalization(&self, email: &Email) -> Result<SendGridPersonalization, MailError> {
        let recipients = email.deduplicated_recipients();
        let mut personalization = SendGridPersonalization {
            to: recipients
                .to
                .into_iter()
                .map(sendgrid_address)
                .collect::<Result<_, MailError>>()?,
            cc: if recipients.cc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .cc
                        .into_iter()
                        .map(sendgrid_address)
                        .collect::<Result<_, MailError>>()?,
                )
            },
            bcc: if recipients.bcc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .bcc
                        .into_iter()
                        .map(sendgrid_address)
                        .collect::<Result<_, MailError>>()?,
                )
            },
            from: None,
            subject: None,
            headers: None,
            dynamic_template_data: None,
            custom_args: None,
            substitutions: None,
            send_at: None,
        };

        // Personalization-level provider options
        if let Some(data) = email.provider_options.get("dynamic_template_data") {
            personalization.dynamic_template_data = Some(data.clone());
        }
        if let Some(args) = email.provider_options.get("custom_args") {
            personalization.custom_args = Some(args.clone());
        }
        if let Some(subs) = email.provider_options.get("substitutions") {
            personalization.substitutions = Some(subs.clone());
        }

        Ok(personalization)
    }

    fn compress_body(&self, body: &[u8]) -> Result<Vec<u8>, MailError> {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(body).map_err(|e| {
            MailError::provider("sendgrid", format!("Failed to compress body: {}", e))
        })?;
        encoder.finish().map_err(|e| {
            MailError::provider("sendgrid", format!("Failed to finish compression: {}", e))
        })
    }
}

fn sendgrid_address(addr: &Address) -> Result<SendGridAddress, MailError> {
    Ok(SendGridAddress {
        email: addr.to_ascii()?,
        name: addr.name.clone(),
    })
}

fn parse_personalizations(custom: &Value) -> Result<Vec<SendGridPersonalization>, MailError> {
    let mut personalizations = Vec::<SendGridPersonalization>::deserialize(custom).map_err(|_| {
        MailError::provider(
            "sendgrid",
            "Invalid personalizations: expected a JSON array of personalization objects with valid fields",
        )
    })?;

    if personalizations.is_empty() || personalizations.iter().any(|p| p.to.is_empty()) {
        return Err(MailError::MissingField("to"));
    }

    for personalization in &mut personalizations {
        for addr in &mut personalization.to {
            validate_sendgrid_address(addr)?;
        }
        if let Some(cc) = &mut personalization.cc {
            for addr in cc {
                validate_sendgrid_address(addr)?;
            }
        }
        if let Some(bcc) = &mut personalization.bcc {
            for addr in bcc {
                validate_sendgrid_address(addr)?;
            }
        }
        if let Some(from) = &mut personalization.from {
            validate_sendgrid_address(from)?;
        }
        if let Some(subject) = &personalization.subject {
            validate_header_component("subject", subject)?;
        }
        if let Some(headers) = &personalization.headers {
            for (name, value) in headers {
                validate_header_name(name)?;
                validate_header_component("header value", value)?;
            }
        }
    }

    Ok(personalizations)
}

fn validate_sendgrid_address(addr: &mut SendGridAddress) -> Result<(), MailError> {
    if let Some(name) = &addr.name {
        validate_header_component("display name", name)?;
    }

    addr.email = normalize_email_to_ascii(&addr.email)?.into_owned();
    Ok(())
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for SendGridMailer {
    fn prepare_email(
        &self,
        email: Email,
        default_from: Option<Address>,
    ) -> Result<PreparedEmail, MailError> {
        if email.provider_options.contains_key("personalizations") {
            let mut prepared = PreparedEmail::with_default_from_allowing_empty_to(
                email,
                default_from,
                self.provider_name(),
            )?;
            if let Some(custom) = prepared.provider_options.get("personalizations") {
                let personalizations = parse_personalizations(custom)?;
                prepared.set_provider_state(Arc::new(personalizations));
            }
            Ok(prepared)
        } else {
            PreparedEmail::with_default_from(email, default_from)
        }
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let request = self.build_request(email).await?;

        let url = format!("{}/mail/send", self.base_url);
        let json_body = serde_json::to_vec(&request)?;

        let mut req = self
            .client
            .post(&url)
            .header("Authorization", format!("Bearer {}", self.api_key))
            .header("Content-Type", "application/json")
            .header("User-Agent", format!("missive/{}", crate::VERSION));

        let body = if self.compress {
            req = req.header("Content-Encoding", "gzip");
            self.compress_body(&json_body)?
        } else {
            json_body
        };

        let response = req.body(body).send().await?;

        let status = response.status();

        // SendGrid returns 202 Accepted on success with no body
        if status.is_success() {
            // Extract message ID from X-Message-Id header if present
            let message_id = response
                .headers()
                .get("X-Message-Id")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.to_string())
                .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

            Ok(DeliveryResult::with_response(
                message_id,
                serde_json::json!({ "provider": "sendgrid" }),
            ))
        } else {
            let error: SendGridError = response.json().await.unwrap_or_else(|_| SendGridError {
                errors: vec![SendGridErrorDetail {
                    message: "Unknown error".to_string(),
                    field: None,
                    help: None,
                }],
            });

            let error_msg = error
                .errors
                .iter()
                .map(|e| e.message.as_str())
                .collect::<Vec<_>>()
                .join("; ");

            Err(MailError::provider_with_status(
                "sendgrid",
                error_msg,
                status.as_u16(),
            ))
        }
    }

    fn provider_name(&self) -> &'static str {
        "sendgrid"
    }
}

// ============================================================================
// SendGrid API Types
// ============================================================================

#[derive(Debug, Serialize)]
struct SendGridRequest<'a> {
    personalizations: Cow<'a, [SendGridPersonalization]>,
    from: SendGridAddress,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to: Option<SendGridAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reply_to_list: Option<Vec<SendGridAddress>>,
    subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<Vec<SendGridContent>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<SendGridAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<std::collections::HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    template_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    categories: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    asm: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mail_settings: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tracking_settings: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    send_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    batch_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ip_pool_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SendGridPersonalization {
    to: Vec<SendGridAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<Vec<SendGridAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<Vec<SendGridAddress>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<SendGridAddress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    dynamic_template_data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_args: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    substitutions: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    send_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SendGridAddress {
    email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Debug, Serialize)]
struct SendGridContent {
    #[serde(rename = "type")]
    content_type: String,
    value: String,
}

#[derive(Debug, Serialize)]
struct SendGridAttachment {
    content: String, // Base64 encoded
    filename: String,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    content_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disposition: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SendGridError {
    errors: Vec<SendGridErrorDetail>,
}

#[derive(Debug, Deserialize)]
struct SendGridErrorDetail {
    message: String,
    #[allow(dead_code)]
    field: Option<String>,
    #[allow(dead_code)]
    help: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::Attachment;

    fn personalization_only_email() -> Email {
        Email::new()
            .from("sender@example.com")
            .subject("Hello")
            .text_body("Body")
            .provider_option(
                "personalizations",
                json!([
                    {"to": [{"email": "user1@example.com"}], "subject": "Custom 1"},
                    {"to": [{"email": "user2@例え.jp", "name": "User Two"}]}
                ]),
            )
    }

    #[test]
    fn prepare_email_accepts_valid_personalization_only_email() {
        let mailer = SendGridMailer::new("SG.test");
        let prepared = mailer
            .prepare_email(personalization_only_email(), None)
            .unwrap();
        assert!(prepared.to_addresses().is_empty());
    }

    #[test]
    fn prepare_email_applies_default_from_for_personalization_only_email() {
        let mailer = SendGridMailer::new("SG.test");
        let email = Email::new().subject("Hello").provider_option(
            "personalizations",
            json!([{"to": [{"email": "user@example.com"}]}]),
        );

        let prepared = mailer
            .prepare_email(email, Some(Address::new("default@example.com")))
            .unwrap();
        assert_eq!(
            prepared.from_address().map(Address::email),
            Some("default@example.com")
        );
    }

    #[test]
    fn prepare_email_rejects_shared_validation_failures_with_personalizations() {
        let mailer = SendGridMailer::new("SG.test");

        let bad_from = personalization_only_email().from("not-an-email");
        assert!(matches!(
            mailer.prepare_email(bad_from, None),
            Err(MailError::InvalidAddress(_))
        ));

        let bad_subject = personalization_only_email().subject("Hi\r\nBcc: evil@example.com");
        assert!(matches!(
            mailer.prepare_email(bad_subject, None),
            Err(MailError::BuildError(_))
        ));

        let bad_header = personalization_only_email().header("X-Test", "ok\r\nEvil: 1");
        assert!(matches!(
            mailer.prepare_email(bad_header, None),
            Err(MailError::BuildError(_))
        ));

        let bad_attachment = personalization_only_email()
            .attachment(Attachment::from_bytes("bad\r\nname.txt", b"data".to_vec()));
        assert!(matches!(
            mailer.prepare_email(bad_attachment, None),
            Err(MailError::BuildError(_))
        ));

        let bad_reply_to = personalization_only_email().reply_to("bad@");
        assert!(matches!(
            mailer.prepare_email(bad_reply_to, None),
            Err(MailError::InvalidAddress(_))
        ));
    }

    #[test]
    fn prepare_email_rejects_invalid_personalization_addresses_and_headers() {
        let mailer = SendGridMailer::new("SG.test");

        let bad_to = Email::new()
            .from("sender@example.com")
            .provider_option("personalizations", json!([{"to": [{"email": "bad@"}]}]));
        assert!(matches!(
            mailer.prepare_email(bad_to, None),
            Err(MailError::InvalidAddress(_))
        ));

        let bad_cc = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com"}],
                "cc": [{"email": "@example.com"}]
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_cc, None),
            Err(MailError::InvalidAddress(_))
        ));

        let bad_bcc = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com"}],
                "bcc": [{"email": "a@b@c.com"}]
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_bcc, None),
            Err(MailError::InvalidAddress(_))
        ));

        let bad_name = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com", "name": "Bad\r\nName"}]
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_name, None),
            Err(MailError::BuildError(_))
        ));

        let bad_subject = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com"}],
                "subject": "Bad\r\nSubject"
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_subject, None),
            Err(MailError::BuildError(_))
        ));

        let bad_header = Email::new().from("sender@example.com").provider_option(
            "personalizations",
            json!([{
                "to": [{"email": "good@example.com"}],
                "headers": {"X-Bad: Name": "value"}
            }]),
        );
        assert!(matches!(
            mailer.prepare_email(bad_header, None),
            Err(MailError::BuildError(_))
        ));

        let empty_personalizations = Email::new()
            .from("sender@example.com")
            .provider_option("personalizations", json!([]));
        assert!(matches!(
            mailer.prepare_email(empty_personalizations, None),
            Err(MailError::MissingField("to"))
        ));

        let empty_to_in_personalization = Email::new()
            .from("sender@example.com")
            .provider_option("personalizations", json!([{"to": []}]));
        assert!(matches!(
            mailer.prepare_email(empty_to_in_personalization, None),
            Err(MailError::MissingField("to"))
        ));

        // Even if top-level `to` is set, invalid custom personalizations must still be rejected
        let invalid_with_top_level_to = Email::new()
            .from("sender@example.com")
            .to("top@example.com")
            .provider_option("personalizations", json!([{"to": [{"email": "invalid"}]}]));
        assert!(matches!(
            mailer.prepare_email(invalid_with_top_level_to, None),
            Err(MailError::InvalidAddress(_))
        ));
    }

    #[tokio::test]
    async fn build_request_reuses_cached_punycoded_personalizations() {
        let mailer = SendGridMailer::new("SG.test");
        let prepared = mailer
            .prepare_email(personalization_only_email(), None)
            .unwrap();

        assert!(prepared
            .provider_state::<Vec<SendGridPersonalization>>()
            .is_some());

        let request = mailer.build_request(&prepared).await.unwrap();
        assert!(matches!(request.personalizations, Cow::Borrowed(_)));
        assert_eq!(request.personalizations.len(), 2);
        assert_eq!(
            request.personalizations[0].subject.as_deref(),
            Some("Custom 1")
        );
        assert_eq!(
            request.personalizations[1].to[0].email,
            "user2@xn--r8jz45g.jp"
        );
    }

    #[tokio::test]
    async fn build_request_validates_personalizations_from_generic_prepared_email() {
        let mailer = SendGridMailer::new("SG.test");
        let generic = PreparedEmail::new(
            Email::new()
                .from("sender@example.com")
                .to("top@example.com")
                .subject("Hello")
                .provider_option(
                    "personalizations",
                    json!([{"to": [{"email": "user@例え.jp"}]}]),
                ),
        )
        .unwrap();

        assert!(generic
            .provider_state::<Vec<SendGridPersonalization>>()
            .is_none());

        let request = mailer.build_request(&generic).await.unwrap();
        assert!(matches!(request.personalizations, Cow::Owned(_)));
        assert_eq!(
            request.personalizations[0].to[0].email,
            "user@xn--r8jz45g.jp"
        );
    }

    #[test]
    fn malformed_personalizations_error_never_echoes_raw_pii() {
        let mailer = SendGridMailer::new("SG.test");

        for malformed in [
            json!([{"to": "secret.victim@example.com"}]),
            json!({"to": "secret.victim@example.com"}),
            json!("secret.victim@example.com"),
        ] {
            let email = Email::new()
                .from("sender@example.com")
                .provider_option("personalizations", malformed);
            let err = mailer.prepare_email(email, None).unwrap_err();
            assert!(matches!(
                err,
                MailError::ProviderError {
                    provider: "sendgrid",
                    ..
                }
            ));
            let display = err.to_string();
            let debug = format!("{err:?}");
            assert!(
                !display.contains("secret.victim"),
                "Display leaked raw PII: {display}"
            );
            assert!(
                !debug.contains("secret.victim"),
                "Debug leaked raw PII: {debug}"
            );
        }
    }
}
