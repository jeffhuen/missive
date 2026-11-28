//! Mailtrap API provider.
//!
//! For reference: [Mailtrap API docs](https://api-docs.mailtrap.io/docs/mailtrap-api-docs/67f1d70aeb62c-send-email)
//!
//! # Example
//!
//! ```rust,ignore
//! use missive::providers::MailtrapMailer;
//!
//! let mailer = MailtrapMailer::new("your-api-key");
//! ```
//!
//! ## Sandbox Mode
//!
//! For [sandbox mode](https://api-docs.mailtrap.io/docs/mailtrap-api-docs/bcf61cdc1547e-send-email-early-access):
//!
//! ```rust,ignore
//! let mailer = MailtrapMailer::new("your-api-key")
//!     .sandbox_inbox_id("111111");
//! ```
//!
//! ## Provider Options
//!
//! Mailtrap-specific options can be set via `provider_option`:
//!
//! ```rust,ignore
//! let email = Email::new()
//!     .from("sender@example.com")
//!     .to("recipient@example.com")
//!     .subject("Hello")
//!     .provider_option("category", "welcome")
//!     .provider_option("custom_variables", json!({
//!         "my_var": {"my_message_id": 123},
//!         "my_other_var": {"my_other_id": 1}
//!     }));
//! ```
//!
//! ## Provider Options Reference
//!
//! * `category` (string) - Email category for filtering
//! * `custom_variables` (map) - Custom variables for tracking

use async_trait::async_trait;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::email::{Email, PreparedEmail};
use crate::error::MailError;
use crate::mailer::{DeliveryResult, Mailer};

const MAILTRAP_BASE_URL: &str = "https://send.api.mailtrap.io";
const MAILTRAP_SANDBOX_BASE_URL: &str = "https://sandbox.api.mailtrap.io";
const MAILTRAP_API_ENDPOINT: &str = "/api/send";

/// Mailtrap API email provider.
#[must_use = "MailtrapMailer configuration methods return a modified mailer; chain or assign the returned value"]
pub struct MailtrapMailer {
    api_key: String,
    base_url: Option<String>,
    sandbox_inbox_id: Option<String>,
    client: super::HttpClient,
}

impl MailtrapMailer {
    /// Create a new Mailtrap mailer with the given API key.
    pub fn new(api_key: impl Into<String>) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: None,
            sandbox_inbox_id: None,
            client: super::default_http_client(),
        }
    }

    /// Create with a custom reqwest client.
    pub fn with_client(api_key: impl Into<String>, client: Client) -> Self {
        Self {
            api_key: api_key.into(),
            base_url: None,
            sandbox_inbox_id: None,
            client: client.into(),
        }
    }

    /// Set a custom base URL.
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Enable sandbox mode with the given inbox ID.
    pub fn sandbox_inbox_id(mut self, inbox_id: impl Into<String>) -> Self {
        self.sandbox_inbox_id = Some(inbox_id.into());
        self
    }

    fn prepare_url(&self) -> Result<String, MailError> {
        if let Some(ref inbox_id) = self.sandbox_inbox_id {
            let encoded_inbox_id =
                super::encode_url_path_segment(inbox_id, "Mailtrap sandbox_inbox_id")?;
            let base = self
                .base_url
                .as_deref()
                .unwrap_or(MAILTRAP_SANDBOX_BASE_URL)
                .trim_end_matches('/');
            Ok(format!("{base}{MAILTRAP_API_ENDPOINT}/{encoded_inbox_id}"))
        } else {
            let base = self
                .base_url
                .as_deref()
                .unwrap_or(MAILTRAP_BASE_URL)
                .trim_end_matches('/');
            Ok(format!("{base}{MAILTRAP_API_ENDPOINT}"))
        }
    }

    async fn build_request(&self, email: &Email) -> Result<MailtrapRequest, MailError> {
        let from = email.from.as_ref().ok_or(MailError::MissingField("from"))?;

        if email.to.is_empty() {
            return Err(MailError::MissingField("to"));
        }

        let recipients = email.deduplicated_recipients();

        let mut request = MailtrapRequest {
            from: MailtrapEmailItem {
                email: from.to_ascii()?,
                name: from.name.clone(),
            },
            to: recipients
                .to
                .into_iter()
                .map(|a| {
                    Ok(MailtrapEmailItem {
                        email: a.to_ascii()?,
                        name: a.name.clone(),
                    })
                })
                .collect::<Result<_, MailError>>()?,
            cc: if recipients.cc.is_empty() {
                None
            } else {
                Some(
                    recipients
                        .cc
                        .into_iter()
                        .map(|a| {
                            Ok(MailtrapEmailItem {
                                email: a.to_ascii()?,
                                name: a.name.clone(),
                            })
                        })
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
                        .map(|a| {
                            Ok(MailtrapEmailItem {
                                email: a.to_ascii()?,
                                name: a.name.clone(),
                            })
                        })
                        .collect::<Result<_, MailError>>()?,
                )
            },
            subject: email.subject.clone(),
            text: email.text_body.clone(),
            html: email.html_body.clone(),
            attachments: None,
            headers: None,
            category: None,
            custom_variables: None,
        };

        // Add attachments
        if !email.attachments.is_empty() {
            let mut attachments = Vec::with_capacity(email.attachments.len());
            for a in &email.attachments {
                let attachment = MailtrapAttachment {
                    filename: a.filename.clone(),
                    content_type: a.content_type.clone(),
                    content: a.base64_data_async().await?,
                    disposition: if a.is_inline() {
                        "inline".to_string()
                    } else {
                        "attachment".to_string()
                    },
                    content_id: a
                        .is_inline()
                        .then(|| a.content_id.as_deref().unwrap_or(&a.filename).to_owned()),
                };
                attachments.push(attachment);
            }
            request.attachments = Some(attachments);
        }

        // Build headers (including Reply-To)
        super::ensure_unique_header_names(&email.headers, "Mailtrap")?;
        let mut headers = email.headers.clone();
        if let Some(reply_to) = email.reply_to.first() {
            headers.retain(|(name, _)| !name.eq_ignore_ascii_case("Reply-To"));
            headers.push(("Reply-To".to_string(), reply_to.formatted_rfc5322_ascii()?));
        }
        request.headers = super::OrderedHeaders::from_unique_headers(&headers, "Mailtrap")?;

        // Provider options
        request.category = super::option_str(email, "category")?.map(str::to_owned);
        request.custom_variables = super::option_object(email, "custom_variables")?.cloned();

        Ok(request)
    }
}

fn validate_mailtrap_email(email: &Email) -> Result<(), MailError> {
    if email.from.is_none() {
        return Err(MailError::MissingField("from"));
    }
    if email.to.is_empty() {
        return Err(MailError::MissingField("to"));
    }
    super::ensure_unique_header_names(&email.headers, "Mailtrap")?;
    let _ = super::option_str(email, "category")?;
    let _ = super::option_object(email, "custom_variables")?;
    Ok(())
}

#[cfg_attr(
    all(target_family = "wasm", target_os = "unknown"),
    async_trait(?Send)
)]
#[cfg_attr(not(all(target_family = "wasm", target_os = "unknown")), async_trait)]
impl Mailer for MailtrapMailer {
    fn validate_batch(&self, emails: &[PreparedEmail]) -> Result<(), MailError> {
        PreparedEmail::ensure_all_for_provider(emails, self.provider_name())?;
        if emails.is_empty() {
            return Ok(());
        }
        let _ = self.prepare_url()?;
        for email in emails {
            validate_mailtrap_email(email)?;
        }
        Ok(())
    }

    async fn deliver_prepared(&self, email: &PreparedEmail) -> Result<DeliveryResult, MailError> {
        email.ensure_provider(self.provider_name())?;
        let url = self.prepare_url()?;
        let request = self.build_request(email).await?;

        let response = self
            .client
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&request)
            .send()
            .await?;

        let status = response.status();
        let status_code = status.as_u16();

        if status.is_success() {
            let result: MailtrapResponse = super::read_bounded_json(response, "mailtrap").await?;
            let Some(message_id) = result
                .message_ids
                .iter()
                .find(|id| !id.trim().is_empty())
                .cloned()
            else {
                return Err(MailError::provider_with_status(
                    "mailtrap",
                    "missing message ID in response",
                    status_code,
                ));
            };

            Ok(DeliveryResult::with_response(
                message_id,
                serde_json::json!({
                    "provider": "mailtrap",
                    "message_ids": result.message_ids,
                }),
            ))
        } else {
            let bytes = super::read_bounded_bytes(response, "mailtrap").await?;
            Err(parse_mailtrap_error(&bytes, status_code))
        }
    }

    fn provider_name(&self) -> &'static str {
        "mailtrap"
    }
}

// ============================================================================
// Mailtrap API Types
// ============================================================================

#[derive(Debug, Serialize)]
struct MailtrapRequest {
    from: MailtrapEmailItem,
    to: Vec<MailtrapEmailItem>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cc: Option<Vec<MailtrapEmailItem>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bcc: Option<Vec<MailtrapEmailItem>>,
    subject: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    html: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attachments: Option<Vec<MailtrapAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    headers: Option<super::OrderedHeaders>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_variables: Option<serde_json::Map<String, Value>>,
}

#[derive(Debug, Serialize)]
struct MailtrapEmailItem {
    email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Debug, Serialize)]
struct MailtrapAttachment {
    filename: String,
    #[serde(rename = "type")]
    content_type: String,
    content: String, // Base64 encoded
    disposition: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    content_id: Option<String>,
}

#[derive(Debug, Deserialize)]
struct MailtrapResponse {
    #[serde(default)]
    message_ids: Vec<String>,
}

fn parse_mailtrap_error(bytes: &[u8], status_code: u16) -> MailError {
    let Ok(error) = serde_json::from_slice::<MailtrapError>(bytes) else {
        return super::unparseable_json_error("mailtrap", status_code);
    };

    let message = if error.errors.is_empty() {
        format!("request rejected (HTTP {status_code})")
    } else {
        format!(
            "request rejected with {} error(s) (HTTP {status_code})",
            error.errors.len()
        )
    };

    MailError::provider_with_status("mailtrap", message, status_code)
}

#[derive(Debug, Deserialize)]
struct MailtrapError {
    #[serde(default)]
    errors: Vec<serde::de::IgnoredAny>,
}
